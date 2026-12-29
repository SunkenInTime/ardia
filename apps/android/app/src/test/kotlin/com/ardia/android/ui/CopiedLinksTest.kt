package com.ardia.android.ui

import android.app.Application
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import com.ardia.android.reading.shareText
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CopiedLinksTest {
    private val app: Application = RuntimeEnvironment.getApplication()
    private val clipboard = app.getSystemService(ClipboardManager::class.java)
    private val signed = "https://files.example/a.zip?X-Amz-Expires=60&X-Amz-Signature=ab%2Fcd"
    private val links = mapOf(
        "https://shop.example/item?id=7&utm_source=mail&fbclid=x#reviews" to "https://shop.example/item?id=7#reviews",
        "https://youtu.be/abc?si=tracker&t=42" to "https://youtu.be/abc?t=42",
        signed to signed,
        "content://downloads/7?utm_source=mail" to "content://downloads/7?utm_source=mail",
        "mailto:a@b.example?utm_source=mail" to "mailto:a@b.example?utm_source=mail",
    )

    private fun copied(url: String, isPrivate: Boolean): Pair<String, Boolean> {
        copyLink(app, url, isPrivate)
        val clip = clipboard.primaryClip!!
        return clip.getItemAt(0).text.toString() to (clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true)
    }

    private fun shared(url: String, title: String?): Intent {
        shareLink(app, url, title)
        return shadowOf(app).nextStartedActivity.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)!!
    }

    @Test
    fun copiedAndSharedLinksLoseOnlyTheirTrackers() {
        for ((link, clean) in links) {
            val seen = listOf(copied(link, isPrivate = false), copied(link, isPrivate = true))
            val sent = shared(link, "Shop").getStringExtra(Intent.EXTRA_TEXT)
            println("CLIPBOARD | $link | ${seen.first().first} | $sent")
            assertEquals(listOf(clean to false, clean to true), seen)
            assertEquals(clean, sent)
        }
    }

    @Test
    fun aLinkCopiedAsMarkdownIsCleanAndKeepsAnIncognitoPageSensitive() {
        for ((title, label) in listOf("Shop [new]" to "Shop \\[new\\]", "" to "https://a.example/")) {
            copyLink(app, "https://a.example/?gclid=1", isPrivate = true, markdownTitle = title)
            val clip = clipboard.primaryClip!!
            assertEquals("[$label](https://a.example/)", clip.getItemAt(0).text.toString())
            assertEquals(true, clip.description.extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE))
        }
    }

    @Test
    fun aSharedTitleThatIsAnAddressLosesItsTrackers() {
        assertEquals("https://a.example/", shared("https://a.example/", "https://a.example/?gclid=1").getStringExtra(Intent.EXTRA_SUBJECT))
        for (title in listOf("Sale? Yes & no", "https://a.example/?utm_source=mail - Breaking news")) {
            assertEquals(title, shared("https://a.example/", title).getStringExtra(Intent.EXTRA_SUBJECT))
        }
        shareText(app, "Summary", "https://a.example/?gclid=1")
        val sent = shadowOf(app).nextStartedActivity.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)!!
        assertEquals("https://a.example/", sent.getStringExtra(Intent.EXTRA_SUBJECT))
    }

    @Test
    fun exportedTabsAreCleanAndOneALine() {
        assertEquals("https://a.example/\nhttps://b.example/?q=1", exportedTabs(listOf("https://a.example/?utm_source=x", "https://b.example/?q=1&fbclid=2")))
    }

    @Test
    fun aLinkTheCoreCannotCleanIsCopiedAsItIs() {
        assertEquals("https://a.example/?gclid=1", cleanLink("https://a.example/?gclid=1") { throw UnsatisfiedLinkError() })
        assertEquals("https://a.example/", cleanLinkAsMarkdown("https://a.example/", "A") { _, _ -> throw UnsatisfiedLinkError() })
    }
}
