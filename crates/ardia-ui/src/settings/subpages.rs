mod address_rows;
mod autofill;
mod calls;
mod commands;
mod controls;
mod editor;
mod exact_fields;
mod extension_sites;
mod extensions;
mod install_sheet;
mod menu_popup;
mod passwords;
pub mod search_engine;
mod search_pages;
mod sheets;
mod sites;

use crate::look::Palette;
use crate::primitives::controls::ButtonKind;
use crate::primitives::icons::{Icon, icon};
use crate::primitives::list::group;
use crate::primitives::text_input::{InputEvent, TextInput, text_field_style};
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::settings::data::SettingsQuery;
use crate::settings::memo::{DESCRIBED_ROW_ESTIMATE, Listed, ROW_ESTIMATE, Same, grouped_list};
use crate::settings::panes::Block;
use crate::settings::{SettingsWindowView, data, panes};
use ardia_state::ProfileId;
use gpui::{AnyElement, Context, Entity, SharedString, Subscription, Window, div, prelude::*};
use serde_json::Value;

pub use super::navigation::{Detail, Preferences};
pub use crate::platform_copy::passwords_detail;
use autofill::{CARD_FIELD_NAMES, addresses_page, cards_page, now_year_month, reveal_card};
use calls::{ask_delete, call, call_from_editor, confirm_then, fire};
pub use commands::run;
pub use controls::export_bookmarks_control;
pub(crate) use controls::{TitleLine, row, site_icon, tagged};
use controls::{button, cmd, collection_card, first_header, glyph_button, sub, toggle_control};
pub use editor::{Sheet, close_password_sheet_when_locked, close_sheet};
use editor::{change_fields, name_fields, save_sheet};
pub(crate) use editor::{field_text, open_sheet};
use extension_sites::allow_subdomains;
pub use extension_sites::{GRANT_FAILED, REVOKE_FAILED, site_change_reason};
pub(crate) use extensions::ExtensionRow;
use extensions::extension_page;
pub use extensions::{extensions_header, extensions_of, installed_extensions_list};
use install_sheet::install_sheet;
use menu_popup::{MenuItem, menu_popup};
pub(crate) use passwords::PasswordRow;
use passwords::{passwords_list, reveal_password, unlocked};
use search_pages::{
    SEARCH_FIELD_NAMES, brand_swatch, other_engines_page, run_engine, run_site_search,
    site_search_page,
};
pub use search_pages::{
    engine_description, new_engine_id, new_site_search_id, remove_engine_patch,
    remove_site_search_patch,
};
pub use sheets::sheet;
use sites::{site_page, sites_page};

pub const COMMAND: &str = "settings:sub:";
pub const OPEN: &str = "settings:sub:open:";
pub const OPEN_PASSWORDS: &str = "settings:sub:open:passwords";
pub const OPEN_ADDRESSES: &str = "settings:sub:open:addresses";
pub const OPEN_CARDS: &str = "settings:sub:open:cards";
pub const OPEN_SITES: &str = "settings:sub:open:sites";
pub const OPEN_SITE_SEARCH: &str = "settings:sub:open:siteSearch";
pub const OPEN_OTHER_ENGINES: &str = "settings:sub:open:otherEngines";
pub const EXPORT_BOOKMARKS: &str = "settings:sub:exportBookmarks";
pub const SECTION_TOP: f32 = space::XXL;
pub const SUBPAGE_TOP: f32 = 35.0;
pub const FIELD_WIDTH: f32 = 250.0;
pub const SEARCH_WIDTH: f32 = 200.0;
pub const DETAILS_ICON: f32 = 48.0;
pub const EMPTY_TOP: f32 = 40.0;

#[derive(Default)]
pub struct SubState {
    pub detail: Option<Detail>,
    pub sheet: Option<Sheet>,
    pub fields: Vec<Entity<TextInput>>,
    pub search: Option<Entity<TextInput>>,
    pub query: String,
    pub import_status: Option<String>,
    pub export_status: Option<String>,
    pub site_status: Option<(String, String)>,
    pub bookmarks_status: Option<String>,
    pub bookmarks_busy: bool,
    pub list_input: Option<Entity<TextInput>>,
    pub list_typed: String,
    pub list_tried: bool,
    pub list_note: Option<(String, bool)>,
    pub filters_input: Option<Entity<TextInput>>,
    pub filters_loaded: Option<(ProfileId, String)>,
    pub filters_profile: Option<ProfileId>,
    pub filters_typed: String,
    pub filters_busy: bool,
    pub filters_conflict: bool,
    pub filters_note: Option<(String, bool)>,
    pub data_status: Option<String>,
    pub data_busy: bool,
    pub blocker_asked: std::cell::Cell<bool>,
    pub hidden_profile: Option<ProfileId>,
    pub site_problem: Option<(String, String)>,
    pub engine_pending: Option<ardia_state::settings::EngineMode>,
    pub(crate) reveal_ticket: u64,
    editor: u64,
    pub(crate) address_rows: gpui::ScrollHandle,
    pub(crate) list_watch: Option<Subscription>,
    pub(crate) filters_ticket: u64,
    pub(crate) filters_watch: Option<Subscription>,
    pub(crate) memo: crate::settings::memo::Memos,
    subscriptions: Vec<Subscription>,
    search_watch: Option<Subscription>,
}

impl SubState {
    pub fn sheet_open(&self) -> bool {
        self.sheet.is_some()
    }

    pub(crate) fn open_editor(&mut self, sheet: Sheet) {
        self.renew_editor();
        self.sheet = Some(sheet);
    }

    pub(crate) fn renew_editor(&mut self) -> u64 {
        self.editor += 1;
        self.editor
    }

    pub(crate) fn finish_reset(&mut self, editor: u64, name: String) {
        if self.editor == editor && matches!(self.sheet, Some(Sheet::ResetId { .. })) {
            self.sheet = Some(Sheet::ResetId { done: Some(name) });
        }
    }

    pub fn set_style(
        &self,
        style: crate::primitives::text_input::InputStyle,
        cx: &mut Context<SettingsWindowView>,
    ) {
        if let Some(search) = &self.search {
            search.update(cx, |input, cx| input.set_style(style, cx));
        }
        if let Some(list_input) = &self.list_input {
            list_input.update(cx, |input, cx| input.set_style(style, cx));
        }
        if let Some(filters_input) = &self.filters_input {
            filters_input.update(cx, |input, cx| input.set_style(style, cx));
        }
        for field in &self.fields {
            field.update(cx, |input, cx| input.set_style(style, cx));
        }
    }
}

fn profile_of(view: &SettingsWindowView) -> Option<ProfileId> {
    panes::selected_profile(view)
}

fn value(view: &SettingsWindowView, query: SettingsQuery) -> Option<Value> {
    view.host.settings_value(&query)
}

pub fn prepare_detail(
    view: &mut SettingsWindowView,
    detail: Option<&Detail>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    view.sub.sheet = None;
    view.sub.fields.clear();
    view.sub.subscriptions.clear();
    view.sub.query.clear();
    view.sub.import_status = None;
    view.sub.export_status = None;
    view.sub.site_status = None;
    view.recheck(detail);
    if detail == Some(&Detail::Passwords) {
        let search = view
            .sub
            .search
            .get_or_insert_with(|| cx.new(|cx| TextInput::new("Search", cx).tab_to_next()));
        let search = search.clone();
        let style = text_field_style(&view.look);
        search.update(cx, |input, cx| {
            input.set_style(style, cx);
            input.set_text("", false, cx);
        });
        view.sub.search_watch =
            Some(
                cx.subscribe_in(&search, window, |view, input, event: &InputEvent, _, cx| {
                    view.away = false;
                    if matches!(event, InputEvent::Changed { .. }) {
                        view.sub.query = input.read(cx).text().to_owned();
                        cx.notify();
                    }
                }),
            );
    }
    if detail == Some(&Detail::FilterLists) {
        crate::settings::general_subpages::prepare_list_input(view, window, cx);
        crate::settings::general_subpages::prepare_filters_input(view, window, cx);
        view.host
            .content_blocker_command(crate::site::model::ContentBlockerCommand::Refresh);
    }
    if detail == Some(&Detail::CrashDetails) {
        view.sub.data_status = None;
    }
}

pub(crate) fn drop_search(
    view: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> bool {
    if let Some(search) = &view.sub.search {
        search.update(cx, |input, cx| input.clear(cx));
    }
    !std::mem::take(&mut view.sub.query).is_empty()
}

pub fn open_detail(
    view: &mut SettingsWindowView,
    detail: Option<Detail>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    prepare_detail(view, detail.as_ref(), window, cx);
    view.visit_detail(detail, cx);
}

pub fn blocks(view: &SettingsWindowView) -> Option<Vec<Block>> {
    let detail = view.sub.detail.clone()?;
    let element = match detail {
        Detail::Preferences(page) => {
            return Some(crate::settings::panes::page_blocks(
                view,
                view.pane(),
                Some(page),
            ));
        }
        Detail::FilterLists => crate::settings::general_subpages::filter_lists_page(view),
        Detail::CrashDetails => crate::settings::general_subpages::crash_details_page(view),
        Detail::Plugin(name) => crate::settings::extras::plugin_page(view, &name),
        detail => profile_detail(view, detail)?,
    };
    Some(vec![Block {
        rows: Vec::new(),
        element: div().mt(px(SUBPAGE_TOP)).child(element).into_any_element(),
    }])
}

fn profile_detail(view: &SettingsWindowView, detail: Detail) -> Option<AnyElement> {
    let profile = profile_of(view)?;
    Some(match detail {
        Detail::Passwords => passwords_page(view, &profile),
        Detail::Addresses => addresses_page(view, &profile),
        Detail::Cards => cards_page(view, &profile),
        Detail::Sites => sites_page(view, &profile),
        Detail::Site(origin) => site_page(view, &profile, &origin),
        Detail::SiteSearch => site_search_page(view),
        Detail::OtherEngines => other_engines_page(view),
        Detail::Extension(id) => extension_page(view, &profile, &id),
        Detail::Preferences(_) | Detail::FilterLists | Detail::CrashDetails | Detail::Plugin(_) => {
            return None;
        }
    })
}

pub fn header(
    p: &Palette,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    action: Option<AnyElement>,
) -> AnyElement {
    crate::primitives::list::group_header(p, title, detail)
        .children(action)
        .into_any_element()
}

fn passwords_page(view: &SettingsWindowView, profile: &ProfileId) -> AnyElement {
    let p = view.look.p;
    let mut out: Vec<AnyElement> = vec![first_header(
        &p,
        "Passwords",
        Some(SharedString::new_static(
            crate::platform_copy::PASSWORDS_DETAIL,
        )),
        None,
    )];
    out.push(
        group(
            &p,
            [
                row("passwords-import", &p)
                    .title("Import passwords")
                    .description(view.sub.import_status.clone().unwrap_or_else(|| {
                        "From a CSV exported by Chrome, Safari, Firefox, 1Password, Bitwarden…"
                            .to_owned()
                    }))
                    .child(button(
                        view,
                        "passwords-import-button",
                        "Import CSV…",
                        sub("importPasswords"),
                    ))
                    .into_any_element(),
                row("passwords-export", &p)
                    .title("Export passwords")
                    .description(view.sub.export_status.clone().unwrap_or_else(|| {
                        "To a CSV file. Anyone who can open the file can read your passwords."
                            .to_owned()
                    }))
                    .child(button(
                        view,
                        "passwords-export-button",
                        "Export CSV…",
                        sub("exportPasswords"),
                    ))
                    .into_any_element(),
                row("passwords-apps", &p)
                    .icon(
                        div()
                            .flex_none()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::QuestionCircle, 15., p.icon)),
                    )
                    .title("Password manager apps")
                    .description(crate::platform_copy::current_password_manager_apps_note(
                        crate::settings::extras::in_applications_folder(),
                    ))
                    .into_any_element(),
            ],
        )
        .into_any_element(),
    );
    if !unlocked(view, profile) {
        out.push(
            div()
                .debug_selector(|| "passwords-locked".into())
                .mt(px(EMPTY_TOP))
                .flex()
                .child(
                    crate::primitives::list::empty_state(
                        Icon::LockFill,
                        crate::i18n::t("Passwords are locked"),
                        Some(crate::i18n::t(crate::platform_copy::PASSWORDS_LOCKED_DETAIL).into()),
                        &p,
                    )
                    .child(tagged(
                        "passwords-unlock".into(),
                        button(view, "passwords-unlock", "Unlock", sub("unlock"))
                            .kind(ButtonKind::Primary),
                    )),
                )
                .into_any_element(),
        );
        return div().children(out).into_any_element();
    }
    let list = view.sub.memo.passwords.get(
        view.host.as_ref(),
        SettingsQuery::Passwords(profile.clone()),
        |value| {
            value.as_ref().map(|v| {
                data::passwords_of(v)
                    .into_iter()
                    .map(PasswordRow::new)
                    .collect()
            })
        },
    );
    let query = view.sub.query.clone();
    let title = match list.as_ref() {
        Some(list) => data::plural(list.len(), "Saved Password"),
        None => "Saved Passwords".to_owned(),
    };
    let search = view.sub.search.clone().map(|search| {
        crate::primitives::controls::search_field_box(&search, &p)
            .debug_selector(|| "passwords-search".into())
            .w(px(SEARCH_WIDTH))
            .into_any_element()
    });
    out.push(header(&p, title, None, search));
    let shown =
        view.sub
            .memo
            .passwords_shown
            .get((Same(list.clone()), query.clone()), |(list, query)| {
                let wanted = query.trim().to_lowercase();
                let indices = list
                    .0
                    .iter()
                    .flatten()
                    .enumerate()
                    .filter(|(_, saved)| saved.matches(&wanted))
                    .map(|(index, _)| index)
                    .collect();
                Listed::new(
                    indices,
                    |index| format!("password:{index}"),
                    |_| DESCRIBED_ROW_ESTIMATE,
                )
            });
    if list.is_some() && shown.rows.is_empty() {
        let (title, detail) = if query.trim().is_empty() {
            (
                "No saved passwords",
                "Import a CSV above, or save a password when you sign in to a site.",
            )
        } else {
            (
                "No passwords match",
                "Search by website address or username.",
            )
        };
        out.push(
            group(
                &p,
                [row("passwords-none", &p)
                    .title(title)
                    .description(detail)
                    .into_any_element()],
            )
            .into_any_element(),
        );
    } else {
        let saved_rows = list.as_deref().unwrap_or_default();
        out.push(grouped_list(
            &p,
            format!("settings:passwords:{profile}"),
            &view.scroll,
            &shown,
            |ix| {
                let index = shown.rows[ix];
                let saved = &saved_rows[index].saved;
                let username = if saved.username.is_empty() {
                    "(no username)".to_owned()
                } else {
                    saved.username.clone()
                };
                let emit = view.emit.clone();
                let open = format!("{COMMAND}password:{index}");
                tagged(
                    format!("password:{index}"),
                    row(format!("password:{index}"), &p)
                        .icon(site_icon(view, profile, &saved.origin, 16.))
                        .title_line(data::host_label(&saved.origin))
                        .description(username)
                        .on_click(move |_, window, cx| emit.send(cmd(open.clone()), window, cx)),
                )
            },
        ));
    }
    let never = view.sub.memo.never_saved.get(
        view.host.as_ref(),
        SettingsQuery::NeverSaved(profile.clone()),
        |value| {
            Listed::new(
                value
                    .as_ref()
                    .map(|v| data::origins_of(v, "origins"))
                    .unwrap_or_default(),
                |origin| format!("never:{origin}"),
                |_| ROW_ESTIMATE,
            )
        },
    );
    if !never.rows.is_empty() {
        out.push(header(
            &p,
            "Never saved",
            Some(SharedString::new_static(
                "Sites where you chose “Never on This Site”.",
            )),
            None,
        ));
        out.push(grouped_list(
            &p,
            format!("settings:neverSaved:{profile}"),
            &view.scroll,
            &never,
            |ix| {
                let origin = &never.rows[ix];
                let host = data::host_label(origin);
                let remove = crate::i18n::tf("Remove {name}", &[("name", &host)]);
                row(format!("never:{origin}"), &p)
                    .icon(site_icon(view, profile, origin, 16.))
                    .title_line(host)
                    .child(
                        glyph_button(
                            view,
                            format!("never-remove:{origin}"),
                            Icon::Trash,
                            "Remove",
                            sub(format_args!("allowSaving:{origin}")),
                        )
                        .label(remove),
                    )
                    .into_any_element()
            },
        ));
    }
    div().children(out).into_any_element()
}

static ENGINE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SITE_SEARCH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn engine_patch_for(
    settings: &ardia_state::settings::Settings,
    id: Option<&str>,
    name: &str,
    keyword: &str,
    url: &str,
) -> Result<ardia_state::settings::SettingsPatch, String> {
    engine_patch_with_color(settings, id, name, keyword, url, "")
}

pub fn engine_patch_with_color(
    settings: &ardia_state::settings::Settings,
    id: Option<&str>,
    name: &str,
    keyword: &str,
    url: &str,
    brand_color: &str,
) -> Result<ardia_state::settings::SettingsPatch, String> {
    use ardia_state::omnibox::engines::{all_engines, validate_engine_with_color};
    let mut list = settings.custom_search_engines.clone();
    if let Some(id) = id
        && !list.iter().any(|e| e.id == id)
    {
        return Err("This search engine no longer exists.".to_owned());
    }
    let engines = all_engines(&list, &settings.extension_search_engines, "");
    let mut engine = validate_engine_with_color(name, keyword, url, brand_color, &engines, id)?;
    if settings
        .custom_site_searches
        .iter()
        .any(|s| ardia_state::omnibox::site_search::same_shortcut(&s.keyword, &engine.keyword))
    {
        return Err(format!(
            "“{}” is already used by a site search.",
            engine.keyword
        ));
    }
    match id {
        Some(id) => {
            engine.id = id.to_owned();
            for existing in list.iter_mut() {
                if existing.id == id {
                    *existing = engine.clone();
                }
            }
        }
        None => {
            let counter = ENGINE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            engine.id = new_engine_id(ardia_state::store::now_ms() as u64, counter);
            list.push(engine);
        }
    }
    Ok(ardia_state::settings::SettingsPatch::new().set(
        "customSearchEngines",
        serde_json::to_value(&list).unwrap_or(Value::Array(Vec::new())),
    ))
}

pub fn site_search_patch_for(
    settings: &ardia_state::settings::Settings,
    id: Option<&str>,
    name: &str,
    keyword: &str,
    url: &str,
    brand_color: &str,
) -> Result<ardia_state::settings::SettingsPatch, String> {
    use ardia_state::omnibox::engines::all_engines;
    use ardia_state::omnibox::site_search::validate_site_search;
    let mut list = settings.custom_site_searches.clone();
    if let Some(id) = id
        && !list.iter().any(|s| s.id == id)
    {
        return Err("This site search no longer exists.".to_owned());
    }
    let engines = all_engines(
        &settings.custom_search_engines,
        &settings.extension_search_engines,
        &settings.custom_search_url,
    );
    let mut site = validate_site_search(name, keyword, url, brand_color, &list, &engines, id)?;
    match id {
        Some(id) => {
            site.id = id.to_owned();
            for existing in list.iter_mut() {
                if existing.id == id {
                    *existing = site.clone();
                }
            }
        }
        None => {
            let counter =
                SITE_SEARCH_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            site.id = new_site_search_id(ardia_state::store::now_ms() as u64, counter);
            list.push(site);
        }
    }
    Ok(ardia_state::settings::SettingsPatch::new().set(
        "customSiteSearches",
        serde_json::to_value(&list).unwrap_or(Value::Array(Vec::new())),
    ))
}

static SITE_SHEETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_site_sheet() -> u64 {
    SITE_SHEETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}
