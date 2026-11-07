//! Validated, per-iframe host configuration. No transport or networking lives in the UI layer.
use crate::{i18n, theme::Tokens};
use egui::{Color32, Context, Id};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const ACTIVE: bool = cfg!(all(feature = "embedded", target_arch = "wasm32"));
#[derive(Clone, Default)]
pub struct Config {
    pub color_scheme: Option<String>,
    pub locale: Option<String>,
    pub branding: Option<String>,
    pub ack_save: bool,
    theme: BTreeMap<String, Value>,
    chrome: BTreeMap<String, bool>,
}
fn id() -> Id {
    Id::unique("embedded-host-config")
}
pub fn current(ctx: &Context) -> Config {
    ctx.data(|d| d.get_temp::<Config>(id())).unwrap_or_default()
}

/// Unspecified controls remain visible. Native builds preserve their original behavior.
pub fn visible(ctx: &Context, key: &str) -> bool {
    !ACTIVE || current(ctx).chrome.get(key).copied().unwrap_or(true)
}

/// Only canonical #RGB, #RRGGBB and #RRGGBBAA strings are accepted; no CSS or executable text.
fn color(value: &Value) -> Option<Color32> {
    let text = value.as_str()?.strip_prefix('#')?;
    if !text.is_ascii() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let expanded = if text.len() == 3 { text.chars().flat_map(|c| [c, c]).collect::<String>() } else { text.to_string() };
    if !matches!(expanded.len(), 6 | 8) {
        return None;
    }
    let n = u32::from_str_radix(&expanded, 16).ok()?;
    let rgba = if expanded.len() == 6 { (n << 8) | 255 } else { n };
    Some(Color32::from_rgba_unmultiplied((rgba >> 24) as u8, (rgba >> 16) as u8, (rgba >> 8) as u8, rgba as u8))
}
fn canonical(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
fn colors(value: &Value) -> Option<[Color32; 5]> {
    let values = value.as_array()?;
    if values.len() != 5 {
        return None;
    }
    let mut out = [Color32::TRANSPARENT; 5];
    for (slot, v) in out.iter_mut().zip(values) {
        *slot = color(v)?;
    }
    Some(out)
}
fn valid_token(key: &str, value: &Value) -> bool {
    match key {
        "dialog" | "popup" | "toast" | "tooltip" | "toolstrip" | "scrollbar" | "scrollbar_thumb" | "backstage_nav" | "backstage_content" => {
            color(value).is_some()
        }
        "title_bar" | "ribbon" | "tab_strip" | "canvas" | "panel" | "border" | "border_strong" | "text" | "text_dim" | "text_disabled" | "icon"
        | "hover" | "pressed" | "checked" | "accent" | "nav" | "accent_text" | "on_accent" | "input" | "input_border" | "group_label" | "ruler"
        | "ruler_margin" | "ruler_tick" | "status_bar" | "selection" | "find_highlight" | "page_shadow" | "handle" | "handle_shadow" | "guide"
        | "equation_box" | "crop_handle" | "crop_dim" | "balloon" | "markup_area" | "markup_edge" | "resolved_text" | "menu" | "blue" | "red"
        | "green" | "orange" | "close_hover" | "close_pressed" | "on_close" => color(value).is_some(),
        "author_colors" => colors(value).is_some(),
        "leader_colors" => colors(value).is_some(),
        "accent_soft" => color(value).is_some(),
        _ => false,
    }
}
/// Parse a bounded object and report every invalid/unknown field without changing its old value.
/// Configurations merge, so a later message can change one control or restore it with true.
pub fn configure(ctx: &Context, input: &Value) -> Value {
    let mut config = current(ctx);
    let mut applied = Vec::<String>::new();
    let mut ignored = Vec::<String>::new();
    if let Some(fields) = input.as_object().filter(|o| o.len() <= 128) {
        for (key, value) in fields {
            let good = match key.as_str() {
                "type" => continue,
                "ackSave" => {
                    if let Some(on) = value.as_bool() {
                        config.ack_save = on;
                        true
                    } else {
                        false
                    }
                }
                "branding" => {
                    if let Some(entries) = value.as_object() {
                        for (k, v) in entries {
                            if k == "name"
                                && let Some(name) = crate::host_state::branding(v)
                            {
                                config.branding = Some(name);
                                applied.push("branding.name".into());
                                continue;
                            }
                            ignored.push(format!("branding.{k}"));
                        }
                        continue;
                    } else {
                        false
                    }
                }
                "colorScheme" => {
                    if let Some(v) = value.as_str().filter(|v| matches!(*v, "light" | "dark" | "system")) {
                        config.color_scheme = Some(v.into());
                        true
                    } else {
                        false
                    }
                }
                "locale" => {
                    if let Some(v) = value.as_str().filter(|v| i18n::Lang::from_code(v).is_some()) {
                        config.locale = Some(v.into());
                        true
                    } else {
                        false
                    }
                }
                "theme" | "chrome" => {
                    if let Some(entries) = value.as_object().filter(|o| o.len() <= 128) {
                        for (name, v) in entries {
                            let path = format!("{key}.{name}");
                            let token = canonical(name);
                            let ok = if key == "theme" {
                                if valid_token(&token, v) {
                                    config.theme.insert(token, v.clone());
                                    true
                                } else {
                                    false
                                }
                            } else if CHROME_KEYS.contains(&name.as_str()) {
                                if let Some(on) = v.as_bool() {
                                    config.chrome.insert(name.clone(), on);
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if ok { applied.push(path) } else { ignored.push(path) }
                        }
                        continue;
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if good { applied.push(key.clone()) } else { ignored.push(key.clone()) }
        }
    } else {
        ignored.push("message".into());
    }
    ctx.data_mut(|d| {
        d.insert_temp(id(), config);
        if !applied.is_empty() {
            d.insert_temp(Id::unique("embedded-config-changed"), true);
        }
    });
    ctx.request_repaint();
    json!({"applied":applied,"ignored":ignored})
}
fn assign_color(slot: &mut Color32, value: &Value) {
    if let Some(c) = color(value) {
        *slot = c;
    }
}
pub fn tokens(ctx: &Context, t: Tokens) -> Tokens {
    if !ACTIVE {
        return t;
    }
    configured_tokens(t, current(ctx))
}
fn configured_tokens(mut t: Tokens, config: Config) -> Tokens {
    {
        for (key, value) in config.theme.clone() {
            match key.as_str() {
                "title_bar" => {
                    assign_color(&mut t.title_bar, &value);
                }
                "ribbon" => {
                    assign_color(&mut t.ribbon, &value);
                }
                "tab_strip" => {
                    assign_color(&mut t.tab_strip, &value);
                }
                "canvas" => {
                    assign_color(&mut t.canvas, &value);
                }
                "panel" => {
                    assign_color(&mut t.panel, &value);
                }
                "border" => {
                    assign_color(&mut t.border, &value);
                }
                "border_strong" => {
                    assign_color(&mut t.border_strong, &value);
                }
                "text" => {
                    assign_color(&mut t.text, &value);
                }
                "text_dim" => {
                    assign_color(&mut t.text_dim, &value);
                }
                "text_disabled" => {
                    assign_color(&mut t.text_disabled, &value);
                }
                "icon" => {
                    assign_color(&mut t.icon, &value);
                }
                "hover" => {
                    assign_color(&mut t.hover, &value);
                }
                "pressed" => {
                    assign_color(&mut t.pressed, &value);
                }
                "checked" => {
                    assign_color(&mut t.checked, &value);
                }
                "accent" => {
                    assign_color(&mut t.accent, &value);
                }
                "nav" => {
                    assign_color(&mut t.nav, &value);
                }
                "accent_text" => {
                    assign_color(&mut t.accent_text, &value);
                }
                "on_accent" => {
                    assign_color(&mut t.on_accent, &value);
                }
                "input" => {
                    assign_color(&mut t.input, &value);
                }
                "input_border" => {
                    assign_color(&mut t.input_border, &value);
                }
                "group_label" => {
                    assign_color(&mut t.group_label, &value);
                }
                "ruler" => {
                    assign_color(&mut t.ruler, &value);
                }
                "ruler_margin" => {
                    assign_color(&mut t.ruler_margin, &value);
                }
                "ruler_tick" => {
                    assign_color(&mut t.ruler_tick, &value);
                }
                "status_bar" => {
                    assign_color(&mut t.status_bar, &value);
                }
                "selection" => {
                    assign_color(&mut t.selection, &value);
                }
                "find_highlight" => {
                    assign_color(&mut t.find_highlight, &value);
                }
                "page_shadow" => {
                    assign_color(&mut t.page_shadow, &value);
                }
                "handle" => {
                    assign_color(&mut t.handle, &value);
                }
                "handle_shadow" => {
                    assign_color(&mut t.handle_shadow, &value);
                }
                "guide" => {
                    assign_color(&mut t.guide, &value);
                }
                "equation_box" => {
                    assign_color(&mut t.equation_box, &value);
                }
                "crop_handle" => {
                    assign_color(&mut t.crop_handle, &value);
                }
                "crop_dim" => {
                    assign_color(&mut t.crop_dim, &value);
                }
                "balloon" => {
                    assign_color(&mut t.balloon, &value);
                }
                "markup_area" => {
                    assign_color(&mut t.markup_area, &value);
                }
                "markup_edge" => {
                    assign_color(&mut t.markup_edge, &value);
                }
                "resolved_text" => {
                    assign_color(&mut t.resolved_text, &value);
                }
                "menu" => {
                    assign_color(&mut t.menu, &value);
                }
                "blue" => {
                    assign_color(&mut t.blue, &value);
                }
                "red" => {
                    assign_color(&mut t.red, &value);
                }
                "green" => {
                    assign_color(&mut t.green, &value);
                }
                "orange" => {
                    assign_color(&mut t.orange, &value);
                }
                "close_hover" => {
                    assign_color(&mut t.close_hover, &value);
                }
                "close_pressed" => {
                    assign_color(&mut t.close_pressed, &value);
                }
                "on_close" => {
                    assign_color(&mut t.on_close, &value);
                }
                "author_colors" => {
                    if let Some(c) = colors(&value) {
                        t.author_colors = c;
                    }
                }
                "leader_colors" => {
                    if let Some(c) = colors(&value) {
                        t.leader_colors = c;
                    }
                }
                "accent_soft" => {
                    assign_color(&mut t.checked, &value);
                }
                _ => {}
            }
        }
    }
    {
        t.dialog = t.menu;
        t.popup = t.menu;
        t.toast = t.menu;
        t.tooltip = t.menu;
        t.toolstrip = t.ribbon;
        t.scrollbar = t.panel;
        t.scrollbar_thumb = t.hover;
        t.backstage_nav = t.nav;
        t.backstage_content = t.ribbon;
        for (key, value) in config.theme.clone() {
            if let Some(c) = color(&value) {
                match key.as_str() {
                    "dialog" => t.dialog = c,
                    "popup" => t.popup = c,
                    "toast" => t.toast = c,
                    "tooltip" => t.tooltip = c,
                    "toolstrip" => t.toolstrip = c,
                    "scrollbar" => t.scrollbar = c,
                    "scrollbar_thumb" => t.scrollbar_thumb = c,
                    "backstage_nav" => t.backstage_nav = c,
                    "backstage_content" => t.backstage_content = c,
                    _ => {}
                }
            }
        }
    }
    t
}
const CHROME_KEYS: &[&str] =
    &["fileNew", "fileClose", "titlebar", "homeTab", "openTab", "autosave", "share", "quickAccessToolbar", "citationsTab", "comments", "editingMode"];
pub fn apply(app: &mut crate::WordApp, ctx: &Context) {
    app.ctx = Some(ctx.clone());
    let brand = current(ctx).branding.unwrap_or_else(|| "Editor".into());
    BRAND.with(|n| *n.borrow_mut() = brand);
    process_actions(app, ctx);
    let c = current(ctx);
    if let Some(s) = c.color_scheme
        && let Some(a) = crate::theme::Appearance::from_code(&s)
    {
        app.ui.theme = a;
    }
    if let Some(l) = c.locale {
        app.ui.language = l;
    }
    if ctx.data_mut(|d| d.remove_temp::<bool>(Id::unique("embedded-config-changed"))).unwrap_or(false) {
        crate::theme::apply(ctx, app.ui.theme);
    }
    if !visible(ctx, "citationsTab") && app.ui.tab == "Zotero" {
        app.ui.tab = "Home".into();
    }
    if !visible(ctx, "homeTab") && app.ui.tab == "Home" {
        app.ui.tab = "Insert".into();
    }
    if app.ui.backstage && !page_visible(ctx, &app.ui.backstage_page) {
        app.ui.backstage_page = ["home", "new", "open", "options"].into_iter().find(|p| page_visible(ctx, p)).unwrap_or("options").into();
    }
}
pub fn page_visible(ctx: &Context, page: &str) -> bool {
    match page {
        "home" => visible(ctx, "homeTab"),
        "open" => visible(ctx, "openTab"),
        "new" => visible(ctx, "fileNew"),
        "close" => visible(ctx, "fileClose"),
        _ => true,
    }
}
pub fn command_allowed(ctx: &Context, id: &str, p: &Value) -> bool {
    if !ACTIVE {
        return true;
    }
    command_policy(ctx, id, p)
}
fn command_policy(ctx: &Context, id: &str, p: &Value) -> bool {
    if id.starts_with("ai.")
        || id.starts_with("view.theme")
        || matches!(id, "ui.theme" | "ui.darkMode" | "view.interfaceTheme" | "references.researcher")
    {
        return false;
    }
    if (id.starts_with("file.new") || id == "create.blank") && !configured_visible(ctx, "fileNew") {
        return false;
    }
    if id.starts_with("file.close") && !configured_visible(ctx, "fileClose") {
        return false;
    }
    if id == "file.options" && p.get("pane").and_then(Value::as_str) == Some("agents") {
        return false;
    }

    if matches!(id, "ui.discord" | "ui.checkForUpdates" | "help.checkForUpdates") || id.starts_with("languagePack.") {
        return false;
    }
    if ((id == "file.open" && p.get("data").is_none()) || id == "ui.openFileDialog") && !configured_visible(ctx, "openTab")
        || id == "file.autosave" && !configured_visible(ctx, "autosave")
        || id == "file.share" && !configured_visible(ctx, "share")
    {
        return false;
    }
    if id.starts_with("ui.zotero.") && !configured_visible(ctx, "citationsTab") || id == "view.commentsPane" && !configured_visible(ctx, "comments") {
        return false;
    }
    if id == "ui.tab" && p.get("tab").and_then(Value::as_str) == Some("Zotero") && !configured_visible(ctx, "citationsTab") {
        return false;
    }
    if id == "ui.backstage" && p.get("page").and_then(Value::as_str).is_some_and(|s| !configured_page_visible(ctx, s)) {
        return false;
    }
    if id == "ui.tab" && p.get("tab").and_then(Value::as_str) == Some("Home") && !configured_visible(ctx, "homeTab") {
        return false;
    }
    true
}

fn configured_visible(ctx: &Context, key: &str) -> bool {
    current(ctx).chrome.get(key).copied().unwrap_or(true)
}

fn configured_page_visible(ctx: &Context, page: &str) -> bool {
    match page {
        "home" => configured_visible(ctx, "homeTab"),
        "open" => configured_visible(ctx, "openTab"),
        "new" => configured_visible(ctx, "fileNew"),
        "close" => configured_visible(ctx, "fileClose"),
        _ => true,
    }
}

thread_local! {static BRAND: std::cell::RefCell<String> = std::cell::RefCell::new("Editor".into());}
pub fn brand_text(text: &str) -> String {
    BRAND.with(|brand| {
        let brand = brand.borrow();
        let mut out = String::new();
        let mut rest = text;
        let names = ["WordCraft", "PdfCraft", "PrintCraft", "ArtCraft"];
        while let Some((at, name)) = names.iter().filter_map(|name| rest.find(name).map(|at| (at, *name))).min_by_key(|(at, _)| *at) {
            out.push_str(&rest[..at]);
            out.push_str(&brand);
            rest = &rest[at + name.len()..];
        }
        out.push_str(rest);
        out
    })
}
pub fn name() -> String {
    BRAND.with(|n| n.borrow().clone())
}
pub fn ack_enabled(ctx: &Context) -> bool {
    ACTIVE && current(ctx).ack_save
}
pub fn begin_save(ctx: &Context, document: u64, revision: u64, bytes: Option<std::sync::Arc<Vec<u8>>>) -> Result<bool, String> {
    if !ack_enabled(ctx) {
        return Ok(false);
    }
    let now = crate::host_state::now();
    crate::host_state::state(ctx).lock().unwrap_or_else(|e| e.into_inner()).begin(crate::host_state::Ticket {
        document,
        revision,
        started: now,
        bytes,
    })?;
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
    Ok(true)
}
pub fn unconfirmed(ctx: &Context, document: u64) -> bool {
    crate::host_state::state(ctx).lock().unwrap_or_else(|e| e.into_inner()).unconfirmed.contains(&document)
}
pub fn normal_saved(ctx: &Context, document: u64) {
    let state = crate::host_state::state(ctx);
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    state.stored_normally(document);
}
pub fn force_save(ctx: &Context) -> bool {
    crate::host_state::state(ctx).lock().unwrap_or_else(|e| e.into_inner()).force_save
}

fn process_actions(app: &mut crate::WordApp, ctx: &Context) {
    use crate::host_state::{Action, state};
    let shared = state(ctx);
    let actions = {
        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
        s.expire(crate::host_state::now());
        if s.pending.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        std::mem::take(&mut s.actions)
    };
    for action in actions {
        match action {
            Action::Open { name, bytes } => {
                let result = app.run("file.open", serde_json::json!({"path":name,"data":wordcraft_engine::cmd::insert::base64_encode(&bytes)}));
                complete_host_open(app, &result);
                if result.as_ref().ok().is_some_and(|v| v.get("id").is_some()) {
                    app.ui.backstage = false;
                }
            }
            Action::Rename(name) => {
                app.session.path = Some(std::path::PathBuf::from(&name));
                app.session.file_name = Some(name);
            }
            Action::RequestSave => {
                if shared.lock().unwrap_or_else(|e| e.into_inner()).pending.is_some() {
                    continue;
                }
                shared.lock().unwrap_or_else(|e| e.into_inner()).force_save = true;
                if let Err(error) = app.run("file.save", serde_json::json!({})) {
                    shared.lock().unwrap_or_else(|e| e.into_inner()).error = Some(error.chars().take(200).collect());
                }
                shared.lock().unwrap_or_else(|e| e.into_inner()).force_save = false;
            }
            Action::Saved { ok, error } => {
                let ticket = shared.lock().unwrap_or_else(|e| e.into_inner()).acknowledge(ok, error);
                if let Some(ticket) = ticket {
                    let _ = app.session.with_document(ticket.document, |s| {
                        if s.rev() == ticket.revision {
                            s.dirty = false;
                        }
                    });
                    shared.lock().unwrap_or_else(|e| e.into_inner()).complete(ticket.document);
                }
            }
        }
    }
    if unconfirmed(ctx, app.session.document_id()) {
        app.session.dirty = true;
    }
}
/// Host file loading and its canonicalization establish a baseline, not a user edit.
/// Only a completed open response can use this; a password/save prompt cannot clear existing work.
pub fn complete_host_open(app: &mut crate::WordApp, result: &Result<serde_json::Value, String>) {
    if result.as_ref().ok().is_some_and(|v| {
        v.get("id").and_then(serde_json::Value::as_u64) == Some(app.session.document_id())
            && v.get("alreadyOpen").and_then(serde_json::Value::as_bool) == Some(false)
    }) {
        app.session.dirty = false;
        if let Some(ctx) = &app.ctx {
            ctx.data_mut(|d| d.insert_temp(Id::unique("host-open-dirty-reset"), true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_values_and_merges_without_resetting_good_values() {
        let ctx = Context::default();
        let result = configure(
            &ctx,
            &json!({"colorScheme":"dark","locale":"en","theme":{"accent":"#123456","accentText":"#abc","noSuchToken":"#fff"},"chrome":{"titlebar":false,"openTab":"no","unknown":true},"unknown":true}),
        );
        assert_eq!(result["applied"], json!(["chrome.titlebar", "colorScheme", "locale", "theme.accent", "theme.accentText"]));
        assert_eq!(result["ignored"], json!(["chrome.openTab", "chrome.unknown", "theme.noSuchToken", "unknown"]));
        configure(&ctx, &json!({"colorScheme":false,"locale":"not-a-locale","theme":{"accent":"url(bad)"}}));
        let saved = current(&ctx);
        assert_eq!(saved.color_scheme.as_deref(), Some("dark"));
        assert_eq!(saved.locale.as_deref(), Some("en"));
        assert_eq!(saved.chrome.get("titlebar"), Some(&false));
        assert_eq!(saved.theme.get("accent"), Some(&json!("#123456")));
        configure(&ctx, &json!({"chrome":{"titlebar":true}}));
        assert_eq!(current(&ctx).chrome.get("titlebar"), Some(&true));
    }
    #[test]
    fn rejects_bad_colors_and_nonobjects() {
        for v in [json!("#12"), json!("#12345g"), json!("red"), json!("#１２３"), json!(false), json!(null)] {
            assert!(color(&v).is_none());
        }
        assert!(color(&json!("#aBc")).is_some());
        assert!(color(&json!("#12345678")).is_some());
        assert_eq!(configure(&Context::default(), &json!(null))["ignored"], json!(["message"]));
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    #[test]
    fn hidden_actions_block_shortcuts_but_allow_host_file_bytes() {
        let ctx = Context::default();
        configure(&ctx, &json!({"chrome":{"openTab":false,"homeTab":false,"autosave":false,"share":false}}));
        for id in ["file.open", "ui.openFileDialog", "file.autosave", "file.share", "ui.discord", "ui.checkForUpdates"] {
            assert!(!command_policy(&ctx, id, &json!({})), "{id}");
        }
        assert!(command_policy(&ctx, "file.open", &json!({"data":"bytes"})));
        assert!(!command_policy(&ctx, "ui.tab", &json!({"tab":"Home"})));
        assert!(!command_policy(&ctx, "ui.backstage", &json!({"page":"open"})));
        assert!(command_policy(&ctx, "file.save", &json!({})));
        configure(&ctx, &json!({"chrome":{"openTab":true}}));
        assert!(command_policy(&ctx, "file.open", &json!({})));
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;
    #[test]
    fn a_fresh_blank_host_file_is_clean_until_a_real_edit() {
        let doc = wordcraft_doc::Document::new();
        let bytes = wordcraft_engine::io::save_bytes("blank.docx", &doc).unwrap();
        let mut app = crate::WordApp::new(wordcraft_engine::Session::new(wordcraft_doc::Document::new()), Default::default());
        let result = app.run("file.open", serde_json::json!({"path":"blank.docx","data":wordcraft_engine::cmd::insert::base64_encode(&bytes)}));
        assert!(result.is_ok());
        complete_host_open(&mut app, &result);
        assert!(!app.session.dirty);
        app.run("text.insert", serde_json::json!({"text":"real edit"})).unwrap();
        assert!(app.session.dirty);
    }
}

#[cfg(test)]
mod host_configuration_tests {
    use super::*;
    #[test]
    fn branding_and_ack_values_are_validated_and_merge_live() {
        let ctx = Context::default();
        let reply = configure(&ctx, &json!({"branding":{"name":"Generic Editor","unknown":true},"ackSave":true}));
        assert_eq!(reply["applied"], json!(["ackSave", "branding.name"]));
        assert_eq!(reply["ignored"], json!(["branding.unknown"]));
        configure(&ctx, &json!({"branding":{"name":"x".repeat(41)},"ackSave":"yes"}));
        assert_eq!(current(&ctx).branding.as_deref(), Some("Generic Editor"));
        assert!(current(&ctx).ack_save);
        configure(&ctx, &json!({"ackSave":false}));
        assert!(!current(&ctx).ack_save);
    }
}

#[cfg(test)]
mod host_ack_revision_tests {
    use super::*;
    use crate::host_state::{Action, Ticket, state};
    #[test]
    fn acknowledgement_clears_only_the_saved_revision() {
        let ctx = Context::default();
        let mut app = crate::WordApp::new(wordcraft_engine::Session::new(wordcraft_doc::Document::new()), Default::default());
        app.session.dirty = true;
        let shared = state(&ctx);
        let ticket = Ticket { document: app.session.document_id(), revision: app.session.rev(), started: crate::host_state::now(), bytes: None };
        shared.lock().unwrap().begin(ticket.clone()).unwrap();
        shared.lock().unwrap().actions.push_back(Action::Saved { ok: true, error: None });
        process_actions(&mut app, &ctx);
        assert!(!app.session.dirty);
        shared.lock().unwrap().begin(ticket).unwrap();
        app.run("text.insert", json!({"text":"new user edit"})).unwrap();
        shared.lock().unwrap().actions.push_back(Action::Saved { ok: true, error: None });
        process_actions(&mut app, &ctx);
        assert!(app.session.dirty, "an older stored snapshot cannot clear a newer edit");
    }
}

#[cfg(test)]
mod round3_tests {
    use super::*;
    #[test]
    fn validates_every_surface_slot() {
        let ctx = Context::default();
        for key in ["dialog", "popup", "toast", "tooltip", "toolstrip", "scrollbar", "scrollbarThumb", "backstageNav", "backstageContent"] {
            let result = configure(&ctx, &json!({"theme":{key:"#fd12ab"}}));
            assert_eq!(result["applied"], json!([format!("theme.{key}")]));
            let result = configure(&ctx, &json!({"theme":{key:"invalid"}}));
            assert_eq!(result["ignored"], json!([format!("theme.{key}")]));
        }
    }
    #[test]
    fn new_close_and_removed_preferences_are_not_dispatchable() {
        let ctx = Context::default();
        configure(&ctx, &json!({"chrome":{"fileNew":false,"fileClose":false}}));
        for id in ["file.new", "file.newFromTemplate", "file.close", "file.closeDocument", "ui.theme", "references.researcher"] {
            assert!(!command_policy(&ctx, id, &json!({})), "{id}");
        }
        assert!(!command_policy(&ctx, "ui.backstage", &json!({"page":"new"})));
        assert!(!command_policy(&ctx, "ui.backstage", &json!({"page":"close"})));
        assert!(command_policy(&ctx, "file.save", &json!({})));
    }
}

#[cfg(test)]
mod host_palette_tests {
    use super::*;
    #[test]
    fn each_new_region_uses_its_own_validated_host_color() {
        let ctx = Context::default();
        configure(
            &ctx,
            &json!({"theme":{"dialog":"#ffb2ed","popup":"#b7ffce","toast":"#ffcc85","tooltip":"#e7c7ff","toolstrip":"#95f4f0","scrollbar":"#ffbc7d","scrollbarThumb":"#6c138c","backstageNav":"#79edaa","backstageContent":"#fcdf95"}}),
        );
        let t = configured_tokens(Tokens::light(), current(&ctx));
        for (actual, expected) in [
            (t.dialog, "#ffb2ed"),
            (t.popup, "#b7ffce"),
            (t.toast, "#ffcc85"),
            (t.tooltip, "#e7c7ff"),
            (t.toolstrip, "#95f4f0"),
            (t.scrollbar, "#ffbc7d"),
            (t.scrollbar_thumb, "#6c138c"),
            (t.backstage_nav, "#79edaa"),
            (t.backstage_content, "#fcdf95"),
        ] {
            assert_eq!(Some(actual), color(&json!(expected)), "{expected}");
        }
    }
}
