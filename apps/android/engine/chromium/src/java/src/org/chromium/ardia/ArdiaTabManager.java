package org.chromium.ardia;

import android.content.Context;
import android.graphics.Rect;
import android.view.ActionMode;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import org.jni_zero.JNINamespace;
import org.jni_zero.NativeMethods;

import org.chromium.base.ThreadUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.components.embedder_support.view.ContentView;
import org.chromium.components.embedder_support.view.ContentViewRenderView;
import org.chromium.content_public.browser.ActionModeCallback;
import org.chromium.content_public.browser.ActionModeCallbackHelper;
import org.chromium.content_public.browser.LoadUrlParams;
import org.chromium.content_public.browser.SelectionMenuItem;
import org.chromium.content_public.browser.SelectionPopupController;
import org.chromium.content_public.browser.Visibility;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.base.ViewAndroidDelegate;
import org.chromium.ui.base.WindowAndroid;

@JNINamespace("ardia")
@NullMarked
public class ArdiaTabManager extends FrameLayout {

    public static final class Tab {
        private long mNativeTab;
        private final WebContents mWebContents;
        private final ContentView mContentView;
        private final boolean mIsPrivate;
        private boolean mDestroyed;

        Tab(long nativeTab, WebContents webContents, ContentView contentView, boolean isPrivate) {
            mNativeTab = nativeTab;
            mWebContents = webContents;
            mContentView = contentView;
            mIsPrivate = isPrivate;
        }

        public WebContents getWebContents() {
            return mWebContents;
        }

        public boolean isPrivate() {
            return mIsPrivate;
        }

        public boolean isDestroyed() {
            return mDestroyed || mWebContents.isDestroyed();
        }
    }

    private @Nullable WindowAndroid mWindow;
    private @Nullable ContentViewRenderView mRenderView;
    private @Nullable Tab mActiveTab;

    public ArdiaTabManager(Context context) {
        super(context);
        setWillNotDraw(true);
        setBackground(null);
    }

    public void setWindow(WindowAndroid window) {
        mWindow = window;
        mRenderView = new ContentViewRenderView(getContext());
        mRenderView.onNativeLibraryLoaded(window);
        addView(
                mRenderView,
                0,
                new FrameLayout.LayoutParams(
                        FrameLayout.LayoutParams.MATCH_PARENT,
                        FrameLayout.LayoutParams.MATCH_PARENT));
    }

    public @Nullable Tab getActiveTab() {
        return mActiveTab;
    }

    public Tab openTab(String url, boolean isPrivate) {
        return createTab(url, isPrivate, true);
    }

    public Tab openBackgroundTab(String url, boolean isPrivate) {
        return createTab(url, isPrivate, false);
    }

    private Tab createTab(String url, boolean isPrivate, boolean foreground) {
        ThreadUtils.assertOnUiThread();
        if (mWindow == null || mRenderView == null) {
            throw new IllegalStateException("No render surface");
        }
        long nativeTab = ArdiaTabManagerJni.get().createTab(isPrivate);
        WebContents webContents = ArdiaTabManagerJni.get().getWebContents(nativeTab);
        ContentView contentView =
                ContentView.createContentView(getContext().getApplicationContext(), webContents);
        contentView.setBackground(null);
        ViewAndroidDelegate delegate = ViewAndroidDelegate.createBasicDelegate(contentView);
        webContents.setDelegates(
                "",
                delegate,
                contentView,
                mWindow,
                WebContents.createDefaultInternalsHolder());
        SelectionPopupController.fromWebContents(webContents)
                .setActionModeCallback(actionCallback(webContents));
        Tab tab = new Tab(nativeTab, webContents, contentView, isPrivate);
        if (foreground) {
            selectTab(tab);
        } else {
            webContents.updateWebContentsVisibility(Visibility.HIDDEN);
        }
        webContents.getNavigationController().loadUrl(new LoadUrlParams(url));
        return tab;
    }

    public void setZoomFactor(Tab tab, double zoomFactor) {
        ThreadUtils.assertOnUiThread();
        if (tab.isDestroyed() || tab.mNativeTab == 0) return;
        ArdiaTabManagerJni.get().setZoomFactor(tab.mNativeTab, zoomFactor);
    }

    public void selectTab(Tab next) {
        ThreadUtils.assertOnUiThread();
        if (mRenderView == null) {
            throw new IllegalStateException("No render surface");
        }
        if (mActiveTab == next) {
            next.mWebContents.updateWebContentsVisibility(Visibility.VISIBLE);
            return;
        }
        if (mActiveTab != null) {
            if (!mActiveTab.isDestroyed()) {
                mActiveTab.mWebContents.updateWebContentsVisibility(Visibility.HIDDEN);
            }
            removeView(mActiveTab.mContentView);
        }
        mActiveTab = next;
        if (next.mContentView.getParent() instanceof ViewGroup parent && parent != this) {
            parent.removeView(next.mContentView);
        }
        next.mWebContents.setTopLevelNativeWindow(mWindow);
        addView(
                next.mContentView,
                new FrameLayout.LayoutParams(
                        FrameLayout.LayoutParams.MATCH_PARENT,
                        FrameLayout.LayoutParams.MATCH_PARENT));
        next.mContentView.requestFocus();
        mRenderView.setCurrentWebContents(next.mWebContents);
        next.mWebContents.updateWebContentsVisibility(Visibility.VISIBLE);
    }

    public void attachTab(Tab tab) {
        ThreadUtils.assertOnUiThread();
        if (tab.isDestroyed()) return;
        tab.mWebContents.setTopLevelNativeWindow(mWindow);
    }

    public void detachTab(Tab tab) {
        ThreadUtils.assertOnUiThread();
        if (tab.isDestroyed()) return;
        if (mActiveTab == tab) {
            removeView(tab.mContentView);
            mActiveTab = null;
        }
        tab.mWebContents.updateWebContentsVisibility(Visibility.HIDDEN);
        tab.mWebContents.setTopLevelNativeWindow(null);
    }

    public void closeTab(Tab tab) {
        ThreadUtils.assertOnUiThread();
        if (mActiveTab == tab) {
            removeView(tab.mContentView);
            mActiveTab = null;
        }
        closeDetachedTab(tab);
    }

    public static void closeDetachedTab(Tab tab) {
        ThreadUtils.assertOnUiThread();
        if (tab.mDestroyed) return;
        if (tab.mContentView.getParent() instanceof ViewGroup parent) {
            parent.removeView(tab.mContentView);
        }
        tab.mDestroyed = true;
        long nativeTab = tab.mNativeTab;
        tab.mNativeTab = 0;
        if (nativeTab != 0) {
            ArdiaTabManagerJni.get().closeTab(nativeTab);
        }
    }

    public void resetPrivateSession() {
        ThreadUtils.assertOnUiThread();
        ArdiaTabManagerJni.get().resetPrivateSession();
    }

    public void destroy() {
        if (mActiveTab != null) {
            removeView(mActiveTab.mContentView);
            mActiveTab = null;
        }
        if (mRenderView != null) {
            removeView(mRenderView);
            mRenderView.destroy();
            mRenderView = null;
        }
        mWindow = null;
    }

    private static ActionModeCallback actionCallback(WebContents webContents) {
        final ActionModeCallbackHelper helper =
                SelectionPopupController.fromWebContents(webContents)
                        .getActionModeCallbackHelper();
        return new ActionModeCallback() {
            @Override
            public boolean onCreateActionMode(ActionMode mode, Menu menu) {
                helper.onCreateActionMode(mode, menu);
                return true;
            }

            @Override
            public boolean onPrepareActionMode(ActionMode mode, Menu menu) {
                return helper.onPrepareActionMode(mode, menu);
            }

            @Override
            public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
                return helper.onActionItemClicked(mode, item);
            }

            @Override
            public boolean onDropdownItemClicked(SelectionMenuItem item, boolean closeMenu) {
                return helper.onDropdownItemClicked(item, closeMenu);
            }

            @Override
            public void onDestroyActionMode(ActionMode mode) {
                helper.onDestroyActionMode();
            }

            @Override
            public void onGetContentRect(ActionMode mode, View view, Rect outRect) {
                helper.onGetContentRect(mode, view, outRect);
            }
        };
    }

    @NativeMethods
    interface Natives {
        long createTab(boolean isPrivate);

        WebContents getWebContents(long tabHandle);

        void setZoomFactor(long tabHandle, double zoomFactor);

        void closeTab(long tabHandle);

        void resetPrivateSession();
    }
}
