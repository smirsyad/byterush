use super::anim::{self, fade, lerp_color};
use super::theme::{self, Palette};
use super::widgets::{self, paint_text, Kind};
use crate::engine::{ChecksumLookup, Engine, IntegrationState, ProbeState, ReleasesState, UpdateState};
use crate::model::ChecksumSource;
use crate::i18n::{tr, trf, Language};
use crate::model::*;
use crate::util;
use egui::emath::TSTransform;
use egui::epaint::Shadow;
use egui::{
    pos2, vec2, Align, Align2, Color32, Context, FontId, Frame, Id, Key, Layout, Margin, Order,
    Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Modal shell: dimmed backdrop + dialog that fades, slides and scales in/out
// ---------------------------------------------------------------------------

pub struct ModalOut {
    pub visible: bool,
    pub backdrop_clicked: bool,
}

pub fn modal(
    ctx: &Context,
    pal: &Palette,
    id: Id,
    open: bool,
    width: f32,
    title: &str,
    add: impl FnOnce(&mut Ui),
) -> ModalOut {
    let t = anim::bool_anim(ctx, id.with("t"), open, 13.0);
    let origin_id = id.with("origin");
    if !open && t <= 0.003 {
        ctx.data_mut(|d| d.remove::<Option<egui::Pos2>>(origin_id));
        return ModalOut { visible: false, backdrop_clicked: false };
    }
    // Opened by a click (the Add button, the gear…): it grows out of that spot and shrinks back
    // into it. Opened from the keyboard: from the centre, as before.
    let clicked_at = d_last_click(ctx).filter(|(_, at)| ctx.input(|i| i.time) - at < 0.6).map(|(p, _)| p);
    let origin: Option<egui::Pos2> = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(origin_id, || clicked_at));
    let screen = ctx.screen_rect();
    let mut clicked = false;
    egui::Area::new(id.with("backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha((150.0 * t) as u8));
            clicked = resp.clicked();
        });

    let ease = anim::ease_out_cubic(t);
    let area = egui::Area::new(id)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, if origin.is_some() { 0.0 } else { (1.0 - ease) * 28.0 }))
        .show(ctx, |ui| {
            ui.multiply_opacity(t);
            Frame::default()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0f32, pal.border))
                .corner_radius(16.0)
                .shadow(Shadow { offset: [0, 14], blur: 40, spread: 0, color: pal.shadow })
                .inner_margin(Margin::same(24))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.label(RichText::new(title).size(20.0).color(pal.text));
                    ui.add_space(10.0);
                    if !open {
                        ui.disable();
                    }
                    add(ui);
                });
        });
    let rect = area.response.rect;
    let (s, shift) = match origin {
        Some(o) if anim::enabled() => (0.55 + 0.45 * ease, (o - rect.center()) * (1.0 - ease)),
        _ => (0.93 + 0.07 * ease, egui::Vec2::ZERO),
    };
    ctx.set_transform_layer(
        area.response.layer_id,
        TSTransform::new(rect.center().to_vec2() * (1.0 - s) + shift, s),
    );
    ModalOut { visible: true, backdrop_clicked: clicked && open }
}

/// Where and when the pointer last clicked (recorded by the app every frame).
fn d_last_click(ctx: &Context) -> Option<(egui::Pos2, f64)> {
    ctx.data(|d| d.get_temp::<(egui::Pos2, f64)>(Id::new("last_click")))
}

/// A field's heading; returns it so the field can point to it as its label.
fn field_label(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    // The same style as a toggle row's title, so every setting is headed alike.
    ui.add_space(4.0);
    let r = ui.label(RichText::new(text).color(pal.text));
    ui.add_space(2.0);
    r
}

/// A speed limit in KB/s for a DragValue: whole megabytes read as MB/s ("5 MB/s"), and the
/// parser takes "5 MB/s", "5mb", "512 KB/s" or a bare number of KB/s.
fn kbps_text(v: f64) -> String {
    if v >= 1024.0 && (v as u64) % 1024 == 0 {
        format!("{} MB/s", v as u64 / 1024)
    } else {
        format!("{v:.0} KB/s")
    }
}

fn kbps_parse(t: &str) -> Option<f64> {
    let t = t.trim().to_ascii_lowercase().replace(' ', "");
    let t = t.trim_end_matches("/s").trim_end_matches("ps");
    if let Some(n) = t.strip_suffix("mb").or_else(|| t.strip_suffix('m')) {
        return n.parse::<f64>().ok().map(|v| (v * 1024.0).round());
    }
    let n = t.strip_suffix("kb").or_else(|| t.strip_suffix('k')).unwrap_or(t);
    n.parse::<f64>().ok()
}

fn help(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(pal.text_faint));
}

const REPO_URL: &str = "https://github.com/smirsyad/byterush";
const PRIVACY_URL: &str = "https://smirsyad.github.io/byterush/privacy-policy.html";
const INSPIRATION_URL: &str = "https://github.com/amir1376/ab-download-manager";

/// Settings → About: version, links, license and credits.
fn about(ui: &mut Ui, pal: &Palette, s: &mut Settings, engine: &Engine, changelog: &mut Option<Arc<Mutex<ReleasesState>>>) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let (_, logo) = ui.allocate_space(vec2(52.0, 52.0));
        // Easter egg: three quick clicks on the logo and it streams as if downloading, for 7 s.
        let now = ui.input(|i| i.time);
        let id = Id::new("about_logo_egg");
        if ui.interact(logo, id, Sense::click()).clicked() {
            let (count, last) = ui.ctx().data(|d| d.get_temp::<(u32, f64)>(id.with("clicks"))).unwrap_or((0, f64::NEG_INFINITY));
            let count = if now - last < 0.6 { count + 1 } else { 1 };
            ui.ctx().data_mut(|d| d.insert_temp(id.with("clicks"), (count, now)));
            if count >= 3 {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(id.with("until"), now + 7.0);
                    d.insert_temp(id.with("clicks"), (0u32, now));
                });
            }
        }
        let until = ui.ctx().data(|d| d.get_temp::<f64>(id.with("until"))).unwrap_or(f64::NEG_INFINITY);
        // Eases in and out of the streaming, like the top bar's logo when downloads start and stop.
        let activity = anim::bool_anim(ui.ctx(), id.with("act"), now < until, 4.0);
        if activity > 0.001 || now < until {
            ui.ctx().request_repaint();
        }
        widgets::paint_logo(ui.painter(), logo, now, activity);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(5.0);
            ui.label(RichText::new("ByteRush").size(20.0).color(pal.text));
            let version = trf("about.version", &[("v", &env!("CARGO_PKG_VERSION"))]);
            ui.label(RichText::new(version).size(12.0).color(pal.text_dim));
        });
    });
    ui.add_space(10.0);
    ui.label(RichText::new(tr("about.tagline")).color(pal.text));
    if let Some(dir) = crate::engine::portable_dir() {
        ui.add_space(4.0);
        ui.label(RichText::new(trf("about.portable", &[("folder", &dir.display())])).size(12.0).color(pal.text_dim));
    }
    ui.add_space(10.0);
    // Updates: state of the last check, a button, and the automatic check switch.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let state = engine.update_state();
        if let UpdateState::Available { version, url, .. } = &state {
            if engine.can_self_update() {
                if widgets::button(ui, pal, tr("upd.now"), Kind::Primary, true).clicked() {
                    engine.install_update();
                }
                if link(ui, pal, tr("upd.notes")).clicked() {
                    let _ = open::that(url);
                }
            } else if widgets::button(ui, pal, &trf("upd.get", &[("v", version)]), Kind::Primary, true).clicked() {
                let _ = open::that(url);
            }
        } else if matches!(state, UpdateState::Downloading) {
            widgets::button(ui, pal, tr("upd.now"), Kind::Primary, false);
        } else if widgets::button(ui, pal, tr("upd.check"), Kind::Secondary, state != UpdateState::Checking).clicked() {
            engine.check_update_now();
        }
        let text = match &state {
            UpdateState::Unknown => String::new(),
            UpdateState::Checking => tr("upd.checking").to_string(),
            UpdateState::UpToDate => tr("upd.latest").to_string(),
            UpdateState::Available { version, .. } => trf("upd.available", &[("v", version)]),
            UpdateState::Failed => tr("upd.failed").to_string(),
            UpdateState::Downloading => tr("upd.downloading").to_string(),
            UpdateState::InstallFailed(e) => trf("upd.install_failed", &[("error", e)]),
        };
        ui.label(RichText::new(text).size(12.0).color(pal.text_dim));
    });
    toggle_row(ui, pal, tr("upd.auto"), tr("upd.auto_sub"), &mut s.check_updates);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if widgets::button(ui, pal, tr("about.website"), Kind::Secondary, true).clicked() {
            let _ = open::that(REPO_URL);
        }
        if widgets::button(ui, pal, tr("about.issues"), Kind::Secondary, true).clicked() {
            let _ = open::that(format!("{REPO_URL}/issues"));
        }
        if widgets::button(ui, pal, tr("about.privacy"), Kind::Secondary, true).clicked() {
            let _ = open::that(PRIVACY_URL);
        }
        // Changelog: loads the release notes from GitHub on first click, then toggles them.
        if widgets::button(ui, pal, tr("about.changelog"), Kind::Secondary, true).clicked() {
            if changelog.is_some() {
                *changelog = None;
            } else {
                let slot = Arc::new(Mutex::new(ReleasesState::Loading));
                engine.fetch_releases(slot.clone());
                *changelog = Some(slot);
            }
        }
    });
    if let Some(slot) = changelog {
        ui.add_space(10.0);
        release_notes(ui, pal, &slot.lock().clone());
    }
    ui.add_space(14.0);
    field_label(ui, pal, tr("about.license_title"));
    ui.label(RichText::new(tr("about.license")).color(pal.text));
    if link(ui, pal, tr("about.view_license")).clicked() {
        open_doc("LICENSE.txt", &format!("{REPO_URL}/blob/main/LICENSE"));
    }
    ui.add_space(12.0);
    field_label(ui, pal, tr("about.credits_title"));
    if link(ui, pal, tr("about.inspired")).clicked() {
        let _ = open::that(INSPIRATION_URL);
    }
    ui.add_space(2.0);
    ui.label(RichText::new(tr("about.built_with")).color(pal.text));
    if link(ui, pal, tr("about.third_party")).clicked() {
        open_doc("THIRD-PARTY-LICENSES.txt", &format!("{REPO_URL}/blob/main/THIRD-PARTY-LICENSES.txt"));
    }
}

/// Accent-coloured text that underlines on hover and acts like a link.
fn link(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    let hovered = ui.ctx().memory(|m| m.data.get_temp::<bool>(Id::new(("link_h", text))).unwrap_or(false));
    let mut rt = RichText::new(text).color(pal.accent);
    if hovered {
        rt = rt.underline();
    }
    let resp = ui.add(egui::Label::new(rt).sense(Sense::click()));
    ui.ctx().memory_mut(|m| m.data.insert_temp(Id::new(("link_h", text)), resp.hovered()));
    if resp.has_focus() {
        widgets::focus_ring(ui.painter(), resp.rect.expand(1.0), 4.0, pal);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Opens a document shipped next to the executable (installer and zip), or its online copy.
fn open_doc(file: &str, url: &str) {
    let local = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join(file))).filter(|p| p.is_file());
    let _ = match local {
        Some(path) => open::that(path),
        None => open::that(url),
    };
}

fn toggle_row(ui: &mut Ui, pal: &Palette, title: &str, sub: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let text_w = ui.available_width() - 68.0;
        ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).color(pal.text));
            ui.label(RichText::new(sub).size(12.0).color(pal.text_dim));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = widgets::toggle(ui, pal, value);
            let on = *value;
            r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, title));
            if r.changed() {
                changed = true;
            }
        });
    });
    changed
}

fn input(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .desired_width(f32::INFINITY)
        .margin(Margin::symmetric(10, 7))
}

fn close_requested(ctx: &Context, open: bool, out: &ModalOut) -> bool {
    out.backdrop_clicked || (open && ctx.input(|i| i.key_pressed(Key::Escape)))
}

// ---------------------------------------------------------------------------
// Add download
// ---------------------------------------------------------------------------

pub struct AddRequest {
    pub urls: Vec<String>,
    pub name: Option<String>,
    pub dir: PathBuf,
    pub connections: u8,
    pub queue: u64,
    pub start: bool,
    pub size: Option<u64>,
    pub resumable: bool,
    pub headers: Headers,
    /// Sort by type applies: each link's folder follows its file type (`dir` is the folder of
    /// a single link).
    pub sort: Option<Settings>,
    /// Expected checksum of a single link's file (normalized), if one was given.
    pub checksum: Option<String>,
    /// Where that checksum was found (None: typed in).
    pub checksum_source: Option<ChecksumSource>,
    /// Without a checksum, the engine may look for a published one.
    pub find_checksum: bool,
    /// Replace a file of the same name in the folder (else keep both, renaming the new one).
    pub overwrite: bool,
    /// Several links: checksums the page showed for some of them (link → hash).
    pub page_checksums: std::collections::HashMap<String, String>,
}

pub enum AddResult {
    None,
    Cancel,
    Add(AddRequest),
    /// Show a download that is already in the list (and close the dialog).
    Show(u64),
}

pub struct AddDialog {
    pub open: bool,
    pub visible: bool,
    /// The button that added the download(s), on screen: the new rows fly out of it.
    pub launched_from: Option<Rect>,
    urls: String,
    name: String,
    name_edited: bool,
    dir: String,
    connections: u8,
    queue: u64,
    probe: Arc<Mutex<ProbeState>>,
    probed_for: String,
    last_edit: f64,
    focused: bool,
    card_key: u8,
    card_since: f64,
    headers: Headers,
    /// Settings for "sort by type", while it is on and the folder hasn't been changed by hand.
    sort: Option<Settings>,
    /// The links last checked against the list, and the downloads that already have them.
    dups: (String, Vec<(u64, String)>),
    checksum: String,
    /// Looking for the link's published checksum.
    lookup: Arc<Mutex<ChecksumLookup>>,
    /// The checksum filled in from that lookup, and where it was found.
    checksum_auto: Option<(String, ChecksumSource)>,
    /// The user emptied the filled-in checksum: don't fill or look again.
    checksum_cleared: bool,
    overwrite: bool,
    /// Several links from a page: the checksum it showed for each (link → hash).
    page_checksums: std::collections::HashMap<String, String>,
}

/// How an expected checksum is described: "SHA-256 from SHA256SUMS", "MD5 you entered".
pub(crate) fn checksum_what(algo: &str, source: Option<&ChecksumSource>) -> String {
    match source {
        None => trf("ck.typed", &[("algo", &algo)]),
        Some(s) => {
            let src = match s {
                ChecksumSource::Server => tr("ck.server").to_string(),
                ChecksumSource::GitHub => "GitHub".to_string(),
                ChecksumSource::File(f) => f.clone(),
                ChecksumSource::Page => tr("ck.page").to_string(),
            };
            trf("ck.from", &[("algo", &algo), ("source", &src)])
        }
    }
}

fn parse_urls(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace())
        .map(str::trim)
        .filter(|l| l.starts_with("http://") || l.starts_with("https://") || crate::ftp::is_ftp(l))
        .map(String::from)
        .collect()
}

impl AddDialog {
    pub fn new(text: String, name: Option<String>, headers: Headers, s: &Settings, queue: u64) -> Self {
        Self {
            open: true,
            visible: true,
            urls: text,
            name_edited: name.is_some(),
            name: name.unwrap_or_default(),
            dir: s.download_dir.display().to_string(),
            connections: s.connections,
            queue,
            probe: Arc::new(Mutex::new(ProbeState::Idle)),
            probed_for: String::new(),
            last_edit: f64::NEG_INFINITY,
            focused: false,
            card_key: 255,
            card_since: 0.0,
            headers,
            sort: s.sort_by_type.then(|| s.clone()),
            dups: (String::new(), Vec::new()),
            checksum: String::new(),
            lookup: Arc::new(Mutex::new(ChecksumLookup::Idle)),
            checksum_auto: None,
            checksum_cleared: false,
            overwrite: s.replace_existing,
            page_checksums: std::collections::HashMap::new(),
            launched_from: None,
        }
    }

    /// Checksums the page showed for several of its links ("Download all links").
    pub fn set_page_checksums(&mut self, checksums: Vec<(String, String)>) {
        self.page_checksums = checksums.into_iter().collect();
    }

    /// A checksum found before the dialog looked (the download page's, from the extension).
    pub fn set_found_checksum(&mut self, hash: String, source: ChecksumSource) {
        if self.checksum.trim().is_empty() {
            self.checksum = hash.clone();
            self.checksum_auto = Some((hash, source));
        }
    }

    pub fn append(&mut self, text: &str) {
        if !self.urls.trim().is_empty() {
            self.urls.push('\n');
        }
        self.urls.push_str(text);
    }

    fn build(&self, urls: &[String], start: bool, probe: &ProbeState, lookup: &ChecksumLookup) -> AddResult {
        let (size, resumable) = match probe {
            ProbeState::Done(u, Ok(info)) if urls.len() == 1 && *u == urls[0] => (info.size, info.resumable),
            _ => (None, false),
        };
        let checksum = if urls.len() == 1 { util::parse_checksum(&self.checksum) } else { None };
        let checksum_source = match (&checksum, &self.checksum_auto) {
            (Some(c), Some((h, s))) if c == h => Some(s.clone()),
            _ => None,
        };
        // Several links: each is looked up after it's added. One link: only if the dialog's
        // own lookup hasn't finished (and the user didn't clear what it found).
        let find_checksum = urls.len() > 1
            || (checksum.is_none() && !self.checksum_cleared && !matches!(lookup, ChecksumLookup::Done(u, _) if *u == urls[0]));
        AddResult::Add(AddRequest {
            urls: urls.to_vec(),
            name: (urls.len() == 1 && !self.name.trim().is_empty()).then(|| self.name.trim().to_string()),
            dir: PathBuf::from(self.dir.trim()),
            connections: self.connections,
            queue: self.queue,
            start,
            size,
            resumable,
            headers: self.headers.clone(),
            sort: self.sort.clone(),
            checksum,
            checksum_source,
            find_checksum,
            overwrite: self.overwrite,
            page_checksums: self.page_checksums.iter().filter(|(u, _)| urls.contains(u)).map(|(u, h)| (u.clone(), h.clone())).collect(),
        })
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette, engine: &Engine, queues: &[Queue]) -> AddResult {
        let now = ctx.input(|i| i.time);
        let urls = parse_urls(&self.urls);
        if urls.len() == 1 && urls[0] != self.probed_for && now - self.last_edit > 0.45 {
            // A checksum found for the previous link doesn't belong to this one (the first link
            // keeps one handed over with it).
            let first = self.probed_for.is_empty();
            self.probed_for = urls[0].clone();
            if let Some((h, _)) = self.checksum_auto.take_if(|_| !first) {
                if self.checksum.trim().eq_ignore_ascii_case(&h) {
                    self.checksum.clear();
                }
            }
            self.checksum_cleared = false;
            engine.probe(urls[0].clone(), self.headers.clone(), self.probe.clone(), self.lookup.clone());
        }
        let probe = self.probe.lock().clone();
        let lookup = self.lookup.lock().clone();
        if let ChecksumLookup::Done(u, Some(found)) = &lookup {
            if urls.len() == 1 && *u == urls[0] && self.checksum.trim().is_empty() && !self.checksum_cleared && self.checksum_auto.is_none() {
                self.checksum = found.0.clone();
                self.checksum_auto = Some(found.clone());
            }
        }
        if let ProbeState::Done(u, Ok(info)) = &probe {
            if urls.len() == 1 && *u == urls[0] && !self.name_edited {
                if let Some(n) = &info.file_name {
                    if self.name != *n {
                        self.name = n.clone();
                    }
                }
            }
        }

        // Sorting by type: the folder follows the file name until it's changed by hand.
        let mut sorted_into = None;
        if let Some(s) = &self.sort {
            let dir = match urls.as_slice() {
                [url] => {
                    let name = Some(self.name.trim()).filter(|n| !n.is_empty()).map(String::from).or_else(|| util::filename_from_url(url));
                    let name = name.unwrap_or_default();
                    sorted_into = s.type_folder(Category::from_file_name(&name));
                    s.folder_for(&name)
                }
                _ => s.download_dir.clone(),
            };
            let dir = dir.display().to_string();
            if self.dir != dir {
                self.dir = dir;
            }
        }

        // Links already in the list (checked when the links change, not every frame).
        let key = urls.join("\n");
        if self.dups.0 != key {
            let found = if urls.is_empty() { Vec::new() } else { engine.existing(&urls) };
            self.dups = (key, found);
        }

        let mut result = AddResult::None;
        let open = self.open;
        let out = modal(ctx, pal, Id::new("add_dialog"), open, 540.0, tr("add.title"), |ui| {
            // The fields scroll when the window is too short for all of them; the buttons below
            // stay in view.
            let body_max = (ui.ctx().screen_rect().height() - 230.0).max(160.0);
            ScrollArea::vertical().id_salt("add_body").max_height(body_max).auto_shrink([false, true]).show(ui, |ui| {
            let lbl_add_links = field_label(ui, pal, tr("add.links"));
            // One link per line, never wrapped: a long one runs past the edge (scroll sideways,
            // like an address bar) instead of making the dialog taller. At most 4 lines show.
            let links_id = Id::new("add_links");
            let focused = ui.memory(|m| m.has_focus(links_id));
            let vis = ui.visuals().clone();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let row_h = ui.fonts(|f| f.row_height(&font));
            let text_col = vis.text_color();
            let stroke = if focused { vis.selection.stroke } else { vis.widgets.inactive.bg_stroke };
            let resp = Frame::default()
                .fill(vis.extreme_bg_color)
                .stroke(stroke)
                .corner_radius(vis.widgets.inactive.corner_radius)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::both()
                        .id_salt("add_links_scroll")
                        .max_height(row_h * 4.0 + 2.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let mut layouter = |ui: &Ui, text: &str, _wrap: f32| {
                                let job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), text_col, f32::INFINITY);
                                ui.fonts(|f| f.layout_job(job))
                            };
                            ui.add(
                                TextEdit::multiline(&mut self.urls)
                                    .id(links_id)
                                    .frame(false)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::ZERO)
                                    .hint_text("https://example.com/file.zip")
                                    .layouter(&mut layouter),
                            )
                        })
                        .inner
                })
                .inner;
            let resp = widgets::named(resp, tr("add.links")).labelled_by(lbl_add_links.id);
            if !self.focused {
                resp.request_focus();
                self.focused = true;
            }
            if resp.changed() {
                self.last_edit = now;
            }
            ui.add_space(6.0);
            self.info_card(ui, pal, &urls, &probe, now);
            if let Some((id, name)) = self.dups.1.first().cloned() {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let text = if self.dups.1.len() == 1 {
                        trf("add.dup_one", &[("name", &name)])
                    } else {
                        trf("add.dup_many", &[("n", &self.dups.1.len())])
                    };
                    ui.label(RichText::new(text).size(12.0).color(pal.warning));
                    if link(ui, pal, tr("add.dup_show")).clicked() {
                        result = AddResult::Show(id);
                    }
                });
            }
            if self.headers.iter().any(|(k, _)| k == "cookie") {
                ui.label(RichText::new(format!("🍪  {}", tr("add.session"))).size(12.0).color(pal.text_dim));
            }
            ui.add_space(4.0);

            if urls.len() <= 1 {
                let lbl_add_save_as = field_label(ui, pal, tr("add.save_as"));
                if widgets::named(ui.add(input(&mut self.name).hint_text(tr("add.save_as_hint"))), tr("add.save_as")).labelled_by(lbl_add_save_as.id).changed() {
                    self.name_edited = true;
                }
                let lbl_add_checksum = field_label(ui, pal, tr("add.checksum"));
                let r = widgets::named(ui.add(input(&mut self.checksum).hint_text(tr("add.checksum_hint"))), tr("add.checksum")).labelled_by(lbl_add_checksum.id);
                if r.changed() && self.checksum.trim().is_empty() && self.checksum_auto.is_some() {
                    self.checksum_cleared = true;
                }
                let parsed = util::parse_checksum(&self.checksum);
                if !self.checksum.trim().is_empty() && parsed.is_none() {
                    ui.label(RichText::new(tr("add.checksum_bad")).size(12.0).color(pal.danger));
                } else if let (Some(p), Some((h, src))) = (&parsed, &self.checksum_auto) {
                    if p == h {
                        let what = checksum_what(crate::checksum::algo_name(h), Some(src));
                        ui.label(RichText::new(trf("add.checksum_found", &[("what", &what)])).size(12.0).color(pal.success));
                    }
                } else if self.checksum.trim().is_empty() && matches!(&lookup, ChecksumLookup::Looking(u) if urls.first() == Some(u)) {
                    ui.label(RichText::new(tr("add.checksum_looking")).size(12.0).color(pal.text_faint));
                }
            }
            let lbl_add_save_to = field_label(ui, pal, tr("add.save_to"));
            ui.horizontal(|ui| {
                let w = ui.available_width() - 110.0;
                if widgets::named(ui.add(input(&mut self.dir).desired_width(w)), tr("add.save_to")).labelled_by(lbl_add_save_to.id).changed() {
                    self.sort = None;
                }
                if widgets::button(ui, pal, tr("add.browse"), Kind::Secondary, true).clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_directory(&self.dir).pick_folder() {
                        self.dir = p.display().to_string();
                        self.sort = None;
                    }
                }
            });
            // Says where sorting puts it: the end of a long path is often scrolled out of view.
            let hint = match sorted_into {
                _ if self.sort.is_none() => None,
                _ if urls.len() > 1 => Some(tr("add.sorted_many").to_string()),
                Some(folder) => Some(trf("add.sorted", &[("folder", &folder)])),
                None => None,
            };
            if let Some(hint) = hint {
                ui.label(RichText::new(hint).size(12.0).color(pal.text_dim));
            }
            // A file of that name is already there: keep both (rename the new one) or replace it.
            let name = self.name.trim().to_string();
            if urls.len() == 1 && !name.is_empty() && std::path::Path::new(self.dir.trim()).join(&name).exists() {
                ui.add_space(4.0);
                ui.label(RichText::new(trf("add.exists", &[("name", &name)])).size(12.0).color(pal.warning));
                let mut idx = usize::from(self.overwrite);
                if widgets::segmented(ui, pal, Id::new("add_existing"), &[tr("existing.rename"), tr("existing.replace")], &mut idx, 280.0) {
                    self.overwrite = idx == 1;
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("add.connections")).color(pal.text_dim));
                widgets::named_slider(ui, &mut self.connections, 1..=32, tr("add.connections"), |s| s, |d| d);
            });
            if queues.len() > 1 {
                field_label(ui, pal, tr("add.queue"));
                ui.horizontal_wrapped(|ui| {
                    for q in queues {
                        if widgets::chip(ui, pal, Id::new(("add_q", q.id)), q.display_name(), self.queue == q.id).clicked() {
                            self.queue = q.id;
                        }
                    }
                });
            }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let checksum_ok = urls.len() != 1 || self.checksum.trim().is_empty() || util::parse_checksum(&self.checksum).is_some();
                    let can = !urls.is_empty() && !self.dir.trim().is_empty() && checksum_ok;
                    let submit = ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
                    let dl = widgets::icon_text_button(ui, pal, widgets::Icon::NavDown, tr("add.download"), Kind::Primary, can);
                    if dl.clicked() || (submit && can) {
                        self.launched_from = Some(dl.rect);
                        result = self.build(&urls, true, &probe, &lookup);
                    }
                    let q = widgets::button(ui, pal, tr("add.to_queue"), Kind::Secondary, can);
                    if q.clicked() {
                        self.launched_from = Some(q.rect);
                        result = self.build(&urls, false, &probe, &lookup);
                    }
                    if widgets::button(ui, pal, tr("add.cancel"), Kind::Ghost, true).clicked() {
                        result = AddResult::Cancel;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(tr("add.shortcut")).size(11.0).color(pal.text_faint));
                    });
                });
            });
        });
        self.visible = out.visible;
        if close_requested(ctx, self.open, &out) {
            result = AddResult::Cancel;
        }
        result
    }

    fn info_card(&mut self, ui: &mut Ui, pal: &Palette, urls: &[String], probe: &ProbeState, now: f64) {
        let (rect, card) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        let spoken = match (urls.len(), probe) {
            (0, _) => tr("add.card_hint").to_string(),
            (1, ProbeState::Done(u, Ok(info))) if *u == urls[0] => {
                let name = info.file_name.clone().unwrap_or_else(|| "download".into());
                let size = info.size.map(util::format_size).unwrap_or_else(|| tr("add.unknown_size").into());
                let resume = tr(if info.resumable { "add.resumable" } else { "add.no_resume" });
                format!("{name}, {size}, {resume}")
            }
            (1, ProbeState::Done(u, Err(e))) if *u == urls[0] => format!("{}: {e}", tr("add.cant_read")),
            (1, _) => tr("add.fetching").to_string(),
            (n, _) => trf("add.links_ready", &[("n", &n)]),
        };
        card.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken));
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 10.0, pal.surface2);
        painter.rect_stroke(rect, 10.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);

        let key: u8 = match (urls.len(), probe) {
            (0, _) => 0,
            (1, ProbeState::Done(u, Ok(_))) if *u == urls[0] => 2,
            (1, ProbeState::Done(u, Err(_))) if *u == urls[0] => 3,
            (1, _) => 1,
            _ => 4,
        };
        if key != self.card_key {
            self.card_key = key;
            self.card_since = now;
        }
        // Each state change cross-fades the card content and nudges it upward.
        let a = anim::ease_out_cubic(anim::progress(now, self.card_since, 0.3));
        if a < 1.0 {
            ui.ctx().request_repaint();
        }
        let dy = (1.0 - a) * 6.0;
        let left = pos2(rect.left() + 16.0, rect.center().y + dy);
        let tx = rect.left() + 56.0;
        let maxw = rect.width() - 72.0;
        match key {
            0 => {
                paint_text(&painter, left, Align2::LEFT_CENTER, tr("add.card_hint"), 12.0, fade(pal.text_faint, a), rect.width() - 32.0);
            }
            1 => {
                widgets::paint_spinner(&painter, pos2(rect.left() + 30.0, rect.center().y), 10.0, pal.accent, now);
                paint_text(&painter, pos2(tx, rect.center().y + dy), Align2::LEFT_CENTER, tr("add.fetching"), 14.0, fade(pal.text_dim, a), maxw);
                ui.ctx().request_repaint();
            }
            2 => {
                if let ProbeState::Done(_, Ok(info)) = probe {
                    let name = info.file_name.clone().unwrap_or_else(|| "download".into());
                    let cat = Category::from_file_name(&name);
                    widgets::icon_disc(&painter, pos2(rect.left() + 30.0, rect.center().y), 17.0, cat.icon(), theme::category_color(cat), a);
                    paint_text(&painter, pos2(tx, rect.center().y - 9.0 + dy), Align2::LEFT_CENTER, &name, 14.0, fade(pal.text, a), maxw);
                    let size = info.size.map(util::format_size).unwrap_or_else(|| tr("add.unknown_size").into());
                    let sr = paint_text(&painter, pos2(tx, rect.center().y + 11.0 + dy), Align2::LEFT_CENTER, &size, 12.0, fade(pal.text_dim, a), 140.0);
                    let (txt, col) = if info.resumable {
                        (tr("add.resumable"), pal.success)
                    } else {
                        (tr("add.no_resume"), pal.warning)
                    };
                    paint_text(&painter, pos2(sr.right() + 12.0, rect.center().y + 11.0 + dy), Align2::LEFT_CENTER, txt, 12.0, fade(col, a), maxw - sr.width() - 12.0);
                }
            }
            3 => {
                if let ProbeState::Done(_, Err(e)) = probe {
                    widgets::icon_disc(&painter, pos2(rect.left() + 30.0, rect.center().y), 17.0, "⚠", pal.danger, a);
                    paint_text(&painter, pos2(tx, rect.center().y - 9.0 + dy), Align2::LEFT_CENTER, tr("add.cant_read"), 14.0, fade(pal.text, a), maxw);
                    paint_text(&painter, pos2(tx, rect.center().y + 11.0 + dy), Align2::LEFT_CENTER, e, 12.0, fade(pal.danger, a), maxw);
                }
            }
            _ => {
                widgets::icon_disc(&painter, pos2(rect.left() + 30.0, rect.center().y), 17.0, "🔗", pal.accent, a);
                paint_text(&painter, pos2(tx, rect.center().y - 9.0 + dy), Align2::LEFT_CENTER, &trf("add.links_ready", &[("n", &urls.len())]), 14.0, fade(pal.text, a), maxw);
                let names: Vec<String> = urls.iter().take(3).filter_map(|u| util::filename_from_url(u)).collect();
                paint_text(&painter, pos2(tx, rect.center().y + 11.0 + dy), Align2::LEFT_CENTER, &names.join(", "), 12.0, fade(pal.text_dim, a), maxw);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

pub struct SettingsDialog {
    pub open: bool,
    pub visible: bool,
    pub s: Settings,
    tab: usize,
    dir_text: String,
    /// Settings → About → Changelog, once loaded (or loading).
    changelog: Option<Arc<Mutex<ReleasesState>>>,
    /// Result of the last export or import.
    backup_msg: Option<String>,
}

impl SettingsDialog {
    /// Opens on a given tab (0 General … 3 Integration, 4 About).
    pub fn at_tab(mut self, tab: usize) -> Self {
        self.tab = tab;
        self
    }

    pub fn new(s: Settings) -> Self {
        Self { open: true, visible: true, dir_text: s.download_dir.display().to_string(), s, tab: 0, changelog: None, backup_msg: None }
    }

    /// Returns true when the dialog asks to close.
    pub fn show(&mut self, ctx: &Context, pal: &Palette, engine: &Engine) -> bool {
        let mut close = false;
        let open = self.open;
        let out = modal(ctx, pal, Id::new("settings_dialog"), open, 580.0, tr("set.title"), |ui| {
            let tabs = [
                tr("set.tab_general"),
                tr("set.tab_network"),
                tr("set.tab_appearance"),
                tr("set.tab_integration"),
                tr("set.tab_about"),
            ];
            widgets::segmented(ui, pal, Id::new("settings_tabs"), &tabs, &mut self.tab, ui.available_width());
            ui.add_space(12.0);
            let tf = anim::smooth(ui.ctx(), Id::new("settings_tab_f"), self.tab as f32, 14.0);
            let dist = (tf - self.tab as f32).abs().min(1.0);
            ui.allocate_ui(vec2(ui.available_width(), 400.0), |ui| {
                ui.set_min_height(400.0);
                let jump_id = Id::new(("settings_scroll_to", self.tab));
                let jump = ui.ctx().data_mut(|d| d.remove_temp::<f32>(jump_id));
                let mut area = ScrollArea::vertical()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
                if let Some(y) = jump {
                    area = area.vertical_scroll_offset(y);
                }
                let sc = area
                    .drag_to_scroll(false)
                    .id_salt(("settings_scroll", self.tab))
                    .max_height(400.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.multiply_opacity(1.0 - dist);
                        ui.add_space(dist * 14.0);
                        // Every row ends 14 px short of the edge: room for the scroll bar,
                        // and one right edge for toggles, buttons and fields alike.
                        egui::Frame::NONE.inner_margin(Margin { right: 14, ..Default::default() }).show(ui, |ui| {
                            match self.tab {
                                0 => self.general(ui, pal, engine),
                                1 => self.network(ui, pal),
                                2 => self.appearance(ui, pal),
                                3 => self.integration(ui, pal, engine),
                                _ => about(ui, pal, &mut self.s, engine, &mut self.changelog),
                            }
                        });
                    });
                // More above or below: the edge fades out, a cue that the tab scrolls.
                let view = sc.inner_rect;
                let more_up = anim::smooth(ui.ctx(), Id::new("settings_more_up"), if sc.state.offset.y > 1.0 { 1.0 } else { 0.0 }, 12.0);
                let more_down = anim::smooth(
                    ui.ctx(),
                    Id::new("settings_more_down"),
                    if sc.state.offset.y + view.height() < sc.content_size.y - 1.0 { 1.0 } else { 0.0 },
                    12.0,
                );
                let fade_edge = |top: bool, k: f32| {
                    if k < 0.01 {
                        return;
                    }
                    let h = 28.0;
                    let band = if top {
                        Rect::from_min_size(view.min, vec2(view.width() - 14.0, h))
                    } else {
                        Rect::from_min_size(pos2(view.left(), view.bottom() - h), vec2(view.width() - 14.0, h))
                    };
                    let solid = fade(pal.surface, k);
                    let clear = fade(pal.surface, 0.0);
                    let (a, b) = if top { (solid, clear) } else { (clear, solid) };
                    let mut mesh = egui::Mesh::default();
                    mesh.colored_vertex(band.left_top(), a);
                    mesh.colored_vertex(band.right_top(), a);
                    mesh.colored_vertex(band.left_bottom(), b);
                    mesh.colored_vertex(band.right_bottom(), b);
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(1, 3, 2);
                    ui.painter().add(egui::Shape::mesh(mesh));
                };
                fade_edge(true, more_up);
                fade_edge(false, more_down);
                // A "more below" button: a round chevron that bobs gently; clicking it scrolls
                // most of a page down.
                if more_down > 0.01 {
                    let now = ui.input(|i| i.time);
                    let bob = if anim::enabled() { ((now * 2.4).sin() as f32) * 1.5 } else { 0.0 };
                    let c = pos2(view.center().x - 7.0, view.bottom() - 15.0 + bob * more_down);
                    let hit = Rect::from_center_size(c, vec2(26.0, 26.0));
                    let r = ui.interact(hit, Id::new(("settings_more_btn", self.tab)), Sense::click());
                    let r = widgets::named(r, tr("set.more_below"));
                    let hover = anim::bool_anim(ui.ctx(), r.id.with("h"), r.hovered(), 16.0);
                    let p = ui.painter();
                    p.circle_filled(c, 11.0, fade(lerp_color(pal.surface2, pal.accent, 0.18 + 0.22 * hover), more_down));
                    p.circle_stroke(c, 11.0, Stroke::new(1.0f32, fade(pal.border, more_down)));
                    let col = fade(lerp_color(pal.text_dim, pal.text, hover), more_down);
                    let k = 4.0;
                    let st = Stroke::new(1.6f32, col);
                    p.line_segment([pos2(c.x - k, c.y - k * 0.4), pos2(c.x, c.y + k * 0.6)], st);
                    p.line_segment([pos2(c.x, c.y + k * 0.6), pos2(c.x + k, c.y - k * 0.4)], st);
                    if r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        let y = (sc.state.offset.y + view.height() * 0.8).min(sc.content_size.y - view.height());
                        ui.ctx().data_mut(|d| d.insert_temp(jump_id, y));
                    }
                    anim::request_live_frame(ui.ctx());
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, tr("set.done"), Kind::Primary, true).clicked() {
                        close = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(tr("set.instant")).size(11.0).color(pal.text_faint));
                    });
                });
            });
        });
        self.visible = out.visible;
        close || close_requested(ctx, self.open, &out)
    }

    fn general(&mut self, ui: &mut Ui, pal: &Palette, engine: &Engine) {
        field_label(ui, pal, tr("set.language"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for lang in Language::ALL {
                let label = if lang == Language::System { tr("set.lang_system") } else { lang.native_name() };
                if widgets::chip(ui, pal, Id::new(("lang", format!("{lang:?}"))), label, self.s.language == lang).clicked() {
                    self.s.language = lang;
                }
            }
        });
        ui.add_space(10.0);
        field_label(ui, pal, tr("set.close"));
        let actions = [CloseAction::Ask, CloseAction::Tray, CloseAction::Quit];
        let mut idx = actions.iter().position(|a| *a == self.s.close_action).unwrap_or(0);
        let labels = [tr("set.close_ask"), tr("set.close_tray"), tr("set.close_quit")];
        if widgets::segmented(ui, pal, Id::new("close_action"), &labels, &mut idx, ui.available_width()) {
            self.s.close_action = actions[idx];
        }
        if cfg!(windows) {
            ui.add_space(12.0);
            toggle_row(ui, pal, tr("set.startup"), tr("set.startup_sub"), &mut self.s.start_with_windows);
            // "Start minimized" only applies to sign-in launches, so it unfolds under its parent.
            let reveal = anim::bool_anim(ui.ctx(), Id::new("start_min_reveal"), self.s.start_with_windows, 12.0);
            if reveal > 0.01 {
                ui.add_space(6.0 * reveal);
                ui.scope(|ui| {
                    ui.multiply_opacity(reveal);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.vertical(|ui| {
                            ui.add_enabled_ui(self.s.start_with_windows, |ui| {
                                toggle_row(ui, pal, tr("set.start_min"), tr("set.start_min_sub"), &mut self.s.start_minimized);
                            });
                        });
                    });
                });
            }
        }
        ui.add_space(10.0);
        let lbl_set_folder = field_label(ui, pal, tr("set.folder"));
        ui.horizontal(|ui| {
            let w = ui.available_width() - 110.0;
            if widgets::named(ui.add(input(&mut self.dir_text).desired_width(w)), tr("set.folder")).labelled_by(lbl_set_folder.id).changed() {
                self.s.download_dir = PathBuf::from(self.dir_text.trim());
            }
            if widgets::button(ui, pal, tr("add.browse"), Kind::Secondary, true).clicked() {
                if let Some(p) = rfd::FileDialog::new().set_directory(&self.dir_text).pick_folder() {
                    self.dir_text = p.display().to_string();
                    self.s.download_dir = p;
                }
            }
        });
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.sort_type"), tr("set.sort_type_sub"), &mut self.s.sort_by_type);
        let reveal = anim::bool_anim(ui.ctx(), Id::new("type_folders_reveal"), self.s.sort_by_type, 12.0);
        if reveal > 0.01 {
            ui.scope(|ui| {
                ui.multiply_opacity(reveal);
                if !self.s.sort_by_type {
                    ui.disable();
                }
                ui.label(RichText::new(tr("set.folder_names")).size(12.0).color(pal.text_dim));
                // Two per line: the category's name, then its folder name (hint: the default).
                let cats: Vec<Category> = Category::ALL.into_iter().filter(|c| c.folder().is_some()).collect();
                for pair in cats.chunks(2) {
                    ui.horizontal(|ui| {
                        for cat in pair {
                            let default = cat.folder().unwrap_or_default();
                            ui.allocate_ui_with_layout(vec2(92.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.set_min_width(92.0);
                                ui.add(egui::Label::new(RichText::new(cat.label()).size(12.0).color(pal.text_faint)).truncate());
                            });
                            let name = self.s.type_folders.entry(default.to_string()).or_default();
                            let r = ui.add(TextEdit::singleline(name).hint_text(default).desired_width(140.0));
                            widgets::named(r, cat.label());
                            ui.add_space(12.0);
                        }
                    });
                }
                // Empty entries mean "the default"; they aren't kept.
                self.s.type_folders.retain(|_, v| !v.trim().is_empty());
            });
        }
        ui.add_space(8.0);
        field_label(ui, pal, tr("set.connections"));
        ui.horizontal(|ui| widgets::named_slider(ui, &mut self.s.connections, 1..=32, tr("set.connections"), |s| s, |d| d));
        help(ui, pal, tr("set.connections_help"));
        ui.add_space(10.0);
        field_label(ui, pal, tr("set.auto_clear"));
        let days = [0u32, 1, 7, 30];
        let mut idx = days.iter().position(|d| *d == self.s.auto_clear_days).unwrap_or(0);
        let labels = [tr("set.auto_never"), tr("set.auto_1"), tr("set.auto_7"), tr("set.auto_30")];
        if widgets::segmented(ui, pal, Id::new("auto_clear"), &labels, &mut idx, ui.available_width()) {
            self.s.auto_clear_days = days[idx];
        }
        help(ui, pal, tr("set.auto_clear_help"));
        ui.add_space(12.0);
        toggle_row(ui, pal, tr("set.notify"), tr("set.notify_sub"), &mut self.s.notify);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.desktop"), tr("set.desktop_sub"), &mut self.s.desktop_notify);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.clipboard"), tr("set.clipboard_sub"), &mut self.s.clipboard_watch);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.auto_resume"), tr("set.auto_resume_sub"), &mut self.s.auto_resume);
        ui.add_space(6.0);
        let sub = trf("set.retry_sub", &[("n", &self.s.retry_max)]);
        toggle_row(ui, pal, tr("set.retry"), &sub, &mut self.s.retry_failed);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.extract"), tr("set.extract_sub"), &mut self.s.auto_extract);
        if self.s.auto_extract {
            ui.add_space(6.0);
            toggle_row(ui, pal, tr("set.extract_delete"), tr("set.extract_delete_sub"), &mut self.s.delete_after_extract);
        }
        // Metered connection and battery: keep going, slow down, or pause.
        let actions = [PowerAction::Continue, PowerAction::SlowDown, PowerAction::Pause];
        let labels = [tr("power.continue"), tr("power.slow"), tr("power.pause")];
        for (title, id, value) in [
            (tr("set.metered"), "power_metered", &mut self.s.on_metered),
            (tr("set.battery"), "power_battery", &mut self.s.on_battery),
        ] {
            ui.add_space(8.0);
            field_label(ui, pal, title);
            let mut idx = actions.iter().position(|a| a == value).unwrap_or(0);
            if widgets::segmented(ui, pal, Id::new(id), &labels, &mut idx, ui.available_width()) {
                *value = actions[idx];
            }
        }
        ui.label(RichText::new(tr("set.power_sub")).size(12.0).color(pal.text_faint));
        ui.add_space(8.0);
        field_label(ui, pal, tr("set.existing"));
        let mut idx = usize::from(self.s.replace_existing);
        if widgets::segmented(ui, pal, Id::new("set_existing"), &[tr("existing.rename"), tr("existing.replace")], &mut idx, ui.available_width()) {
            self.s.replace_existing = idx == 1;
        }
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.scan"), tr("set.scan_sub"), &mut self.s.scan_downloads);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.find_ck"), tr("set.find_ck_sub"), &mut self.s.find_checksums);
        // Back up / move to another PC.
        ui.add_space(10.0);
        field_label(ui, pal, tr("set.backup"));
        ui.label(RichText::new(tr("set.backup_sub")).size(12.0).color(pal.text_faint));
        ui.horizontal(|ui| {
            if widgets::button(ui, pal, tr("set.export"), Kind::Secondary, true).clicked() {
                if let Some(path) = rfd::FileDialog::new().set_file_name("ByteRush-backup.json").add_filter("ByteRush backup", &["json"]).save_file() {
                    self.backup_msg = Some(match engine.export(&path) {
                        Ok(()) => trf("set.exported", &[("file", &path.display())]),
                        Err(e) => trf("set.backup_failed", &[("error", &format!("{e:#}"))]),
                    });
                }
            }
            if widgets::button(ui, pal, tr("set.import"), Kind::Secondary, true).clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("ByteRush backup", &["json"]).pick_file() {
                    self.backup_msg = Some(match engine.import(&path) {
                        Ok(sum) => {
                            // The imported settings are now the current ones; don't overwrite them.
                            self.s = engine.settings();
                            self.dir_text = self.s.download_dir.display().to_string();
                            trf("set.imported", &[("n", &sum.downloads), ("q", &sum.queues)])
                        }
                        Err(e) => trf("set.backup_failed", &[("error", &format!("{e:#}"))]),
                    });
                }
            }
        });
        if let Some(msg) = &self.backup_msg {
            ui.label(RichText::new(msg).size(12.0).color(pal.text_dim));
        }
    }

    fn network(&mut self, ui: &mut Ui, pal: &Palette) {
        toggle_row(ui, pal, tr("set.limit"), tr("set.limit_sub"), &mut self.s.speed_limit_enabled);
        let reveal = anim::bool_anim(ui.ctx(), Id::new("limit_reveal"), self.s.speed_limit_enabled, 12.0);
        if reveal > 0.01 {
            ui.scope(|ui| {
                ui.multiply_opacity(reveal);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("set.max_speed")).color(pal.text_dim));
                    let r = ui.add_enabled(
                        self.s.speed_limit_enabled,
                        egui::DragValue::new(&mut self.s.speed_limit_kbps)
                            .range(16..=10_000_000)
                            .speed(16.0)
                            .custom_formatter(|v, _| kbps_text(v))
                            .custom_parser(kbps_parse),
                    );
                    widgets::named(r, tr("set.max_speed"));
                    for (label, v) in [("512 KB/s", 512), ("2 MB/s", 2048), ("10 MB/s", 10240)] {
                        if widgets::chip(ui, pal, Id::new(("preset", v)), label, self.s.speed_limit_kbps == v).clicked() {
                            self.s.speed_limit_kbps = v;
                        }
                    }
                });
            });
        }
        ui.add_space(10.0);
        toggle_row(ui, pal, tr("set.timed"), tr("set.timed_sub"), &mut self.s.timed_limit.enabled);
        let reveal = anim::bool_anim(ui.ctx(), Id::new("timed_reveal"), self.s.timed_limit.enabled, 12.0);
        if reveal > 0.01 {
            ui.scope(|ui| {
                ui.multiply_opacity(reveal);
                if !self.s.timed_limit.enabled {
                    ui.disable();
                }
                let t = &mut self.s.timed_limit;
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("set.timed_from")).color(pal.text_dim));
                    time_edit(ui, &mut t.from_h, &mut t.from_m, tr("set.timed_from"));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("set.timed_to")).color(pal.text_dim));
                    time_edit(ui, &mut t.to_h, &mut t.to_m, tr("set.timed_to"));
                    ui.add_space(12.0);
                    ui.label(RichText::new(tr("set.max_speed")).color(pal.text_dim));
                    let r = ui.add(egui::DragValue::new(&mut t.kbps).range(16..=10_000_000).speed(16.0).custom_formatter(|v, _| kbps_text(v)).custom_parser(kbps_parse));
                    widgets::named(r, tr("set.max_speed"));
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_space(4.0);
                    for (label, v) in [("512 KB/s", 512), ("2 MB/s", 2048), ("10 MB/s", 10240)] {
                        if widgets::chip(ui, pal, Id::new(("timed_preset", v)), label, t.kbps == v).clicked() {
                            t.kbps = v;
                        }
                    }
                    ui.add_space(10.0);
                    let days = ["day.mon", "day.tue", "day.wed", "day.thu", "day.fri", "day.sat", "day.sun"];
                    for (i, d) in days.iter().enumerate() {
                        if widgets::chip(ui, pal, Id::new(("timed_day", i)), tr(d), t.days[i]).clicked() {
                            t.days[i] = !t.days[i];
                        }
                    }
                });
            });
        }
        ui.add_space(12.0);
        field_label(ui, pal, tr("set.retries"));
        ui.horizontal(|ui| widgets::named_slider(ui, &mut self.s.max_retries, 0..=20, tr("set.retries"), |s| s, |d| d));
        help(ui, pal, tr("set.retries_help"));
    }

    fn appearance(&mut self, ui: &mut Ui, pal: &Palette) {
        field_label(ui, pal, tr("set.theme"));
        let system_dark = ui.ctx().system_theme().is_none_or(|t| t == egui::Theme::Dark);
        let accent = theme::accent_color(self.s.accent, theme::is_dark(self.s.theme, system_dark));
        let gap = 10.0;
        let card_w = ((ui.available_width() - 2.0 * gap - 14.0) / 3.0).floor();
        for chunk in ThemeId::ALL.chunks(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for id in chunk {
                    if theme_card(ui, pal, *id, self.s.theme == *id, accent, system_dark, card_w).clicked() {
                        self.s.theme = *id;
                    }
                }
            });
            ui.add_space(4.0);
        }
        ui.add_space(8.0);
        field_label(ui, pal, tr("set.accent"));
        ui.horizontal(|ui| {
            // First swatch: follow the Windows accent colour (marked with a small Windows logo).
            {
                let dark = theme::is_dark(self.s.theme, system_dark);
                let col = theme::accent_color(theme::ACCENT_SYSTEM, dark);
                let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                let id = Id::new(("swatch", "system"));
                let s = anim::bool_anim(ui.ctx(), id, self.s.accent == theme::ACCENT_SYSTEM, 14.0);
                let h = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
                let painter = ui.painter();
                let c = rect.center();
                widgets::dot(painter, c, 11.0 + h * 1.5, col);
                if s > 0.01 {
                    widgets::dot_stroke(painter, c, 13.5 + 2.5 * s, Stroke::new(2.0f32, fade(col, s)));
                    painter.text(c, Align2::CENTER_CENTER, "✔", FontId::proportional(11.0 * s.max(0.3)), fade(Color32::WHITE, s));
                } else {
                    for (dx, dy) in [(-2.3, -2.3), (2.3, -2.3), (-2.3, 2.3), (2.3, 2.3)] {
                        painter.rect_filled(Rect::from_center_size(c + vec2(dx, dy), vec2(3.6, 3.6)), 0.5, Color32::WHITE);
                    }
                }
                if resp.has_focus() {
                    widgets::focus_ring(painter, Rect::from_center_size(c, vec2(26.0, 26.0)), 8.0, pal);
                }
                if resp.clicked() {
                    self.s.accent = theme::ACCENT_SYSTEM;
                }
                resp.on_hover_text(tr("accent.system"));
            }
            for (i, (key, col)) in theme::ACCENTS.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                let id = Id::new(("swatch", i));
                let s = anim::bool_anim(ui.ctx(), id, self.s.accent == i, 14.0);
                let h = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
                let painter = ui.painter();
                let c = rect.center();
                widgets::dot(painter, c, 11.0 + h * 1.5, *col);
                if s > 0.01 {
                    widgets::dot_stroke(painter, c, 13.5 + 2.5 * s, Stroke::new(2.0f32, fade(*col, s)));
                    painter.text(c, Align2::CENTER_CENTER, "✔", FontId::proportional(11.0 * s.max(0.3)), fade(Color32::WHITE, s));
                }
                if resp.clicked() {
                    self.s.accent = i;
                }
                resp.on_hover_text(tr(key));
            }
        });
        ui.add_space(10.0);
        toggle_row(ui, pal, tr("set.compact"), tr("set.compact_sub"), &mut self.s.compact_titlebar);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.compact_rows"), tr("set.compact_rows_sub"), &mut self.s.compact_rows);
        ui.add_space(8.0);
        field_label(ui, pal, tr("set.zoom"));
        ui.horizontal(|ui| {
            let mut pct = (self.s.ui_zoom * 100.0).round();
            if widgets::named_slider(ui, &mut pct, 70.0..=160.0, tr("set.zoom"), |s| s.step_by(10.0), |d| d.suffix("%").speed(1.0).max_decimals(0)).changed() {
                self.s.ui_zoom = pct / 100.0;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tr("set.zoom_keys")).size(12.0).color(pal.text_faint));
        });
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.celebrate"), tr("set.celebrate_sub"), &mut self.s.celebrate);
        ui.add_space(6.0);
        toggle_row(ui, pal, tr("set.reduce"), tr("set.reduce_sub"), &mut self.s.reduce_motion);
        ui.add_space(6.0);
        field_label(ui, pal, tr("set.anim_speed"));
        ui.add_enabled_ui(!self.s.reduce_motion, |ui| {
            ui.horizontal(|ui| {
                widgets::named_slider(ui, &mut self.s.anim_speed, 0.25..=2.5, tr("set.anim_speed"), |s| s, |d| d.suffix("×").fixed_decimals(2).speed(0.01))
            })
        });
    }

    fn integration(&mut self, ui: &mut Ui, pal: &Palette, engine: &Engine) {
        toggle_row(ui, pal, tr("set.integration"), tr("set.integration_sub"), &mut self.s.integration);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("set.port")).color(pal.text_dim));
            let r = ui.add(egui::DragValue::new(&mut self.s.port).range(1024..=65535));
            widgets::named(r, tr("set.port"));
            let (col, txt) = match engine.integration_state() {
                IntegrationState::Listening(p) => (pal.success, trf("set.listening", &[("port", &p)])),
                IntegrationState::Starting => (pal.warning, tr("set.starting").to_string()),
                IntegrationState::Disabled => (pal.text_faint, tr("set.off").to_string()),
                IntegrationState::Failed(e) => (pal.danger, e),
            };
            ui.add_space(8.0);
            let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            widgets::dot(ui.painter(), dot_rect.center(), 3.5, col);
            ui.label(RichText::new(txt).size(12.0).color(pal.text_dim));
        });
        ui.add_space(10.0);
        field_label(ui, pal, tr("set.send_from"));
        let sample = format!(
            "curl -X POST http://127.0.0.1:{}/add \\\n  -d '{{\"url\":\"https://example.com/file.zip\"}}'\n\nGET  http://127.0.0.1:{}/add?url=<link>",
            self.s.port, self.s.port
        );
        Frame::default()
            .fill(pal.input)
            .corner_radius(8.0)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(sample).monospace().size(12.0).color(pal.text_dim));
            });
        ui.add_space(6.0);
        help(ui, pal, tr("set.integration_note"));
    }
}

/// A clickable miniature of a theme: sidebar, list rows, an accent button and its name.
fn theme_card(ui: &mut Ui, pal: &Palette, id: ThemeId, selected: bool, accent: Color32, system_dark: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 104.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, id.label()));
    let key = Id::new(("theme_card", format!("{id:?}")));
    let ctx = ui.ctx();
    let hover = anim::bool_anim(ctx, key.with("h"), resp.hovered(), 16.0);
    let sel = anim::bool_anim(ctx, key.with("s"), selected, 14.0);
    let card = rect.translate(vec2(0.0, -2.0 * hover));
    let preview = Rect::from_min_size(card.min, vec2(card.width(), 74.0));
    let painter = ui.painter();

    if hover > 0.01 {
        painter.rect_filled(preview.translate(vec2(0.0, 4.0)), 10.0, fade(pal.shadow, 0.35 * hover));
    }
    let draw = |p: &egui::Painter, th: &Palette| {
        p.rect_filled(preview, 10.0, th.bg);
        let side = Rect::from_min_max(preview.min, pos2(preview.left() + preview.width() * 0.28, preview.bottom()));
        p.rect_filled(side, egui::CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }, th.sidebar);
        for k in 0..3 {
            let y = side.top() + 14.0 + k as f32 * 12.0;
            let c = if k == 0 { th.accent } else { th.text_faint };
            p.rect_filled(Rect::from_min_size(pos2(side.left() + 8.0, y), vec2(side.width() - 16.0, 4.0)), 2.0, fade(c, 0.8));
        }
        let main_x = side.right() + 8.0;
        for k in 0..3 {
            let row = Rect::from_min_size(pos2(main_x, preview.top() + 10.0 + k as f32 * 17.0), vec2(preview.right() - main_x - 8.0, 13.0));
            p.rect_filled(row, 4.0, if k == 0 { th.row_sel } else { th.surface });
            p.rect_filled(Rect::from_min_size(row.min + vec2(5.0, 4.5), vec2(row.width() * 0.45, 4.0)), 2.0, fade(th.text, 0.75));
        }
        p.rect_filled(Rect::from_min_size(pos2(main_x, preview.bottom() - 13.0), vec2(28.0, 7.0)), 3.5, th.accent);
    };
    if id == ThemeId::System {
        // Half dark, half light.
        let dark = Palette::for_theme(ThemeId::Graphite, accent, true);
        let light = Palette::for_theme(ThemeId::Daylight, accent, false);
        let mid = preview.center().x;
        draw(&painter.with_clip_rect(Rect::from_min_max(preview.min, pos2(mid, preview.bottom()))), &dark);
        draw(&painter.with_clip_rect(Rect::from_min_max(pos2(mid, preview.top()), preview.max)), &light);
    } else {
        draw(painter, &Palette::for_theme(id, accent, system_dark));
    }
    painter.rect_stroke(
        preview,
        10.0,
        Stroke::new(1.0 + 1.5 * sel, lerp_color(lerp_color(pal.border, pal.text_faint, hover), pal.accent, sel)),
        StrokeKind::Outside,
    );
    let label_col = lerp_color(pal.text_dim, pal.text, sel.max(hover));
    let lr = paint_text(painter, pos2(card.center().x, preview.bottom() + 15.0), Align2::CENTER_CENTER, id.label(), 12.0, label_col, card.width() - 24.0);
    if sel > 0.01 {
        let c = pos2(lr.left() - 10.0, lr.center().y);
        widgets::dot(painter, c, 6.0 * sel, pal.accent);
        painter.text(c, Align2::CENTER_CENTER, "✔", FontId::proportional(8.0 * sel), Color32::WHITE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------------------
// Queues & scheduler
// ---------------------------------------------------------------------------

pub struct QueueDialog {
    pub open: bool,
    pub visible: bool,
    selected: u64,
    edit: Option<Queue>,
}

impl QueueDialog {
    pub fn new(selected: u64) -> Self {
        Self { open: true, visible: true, selected, edit: None }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        pal: &Palette,
        engine: &Engine,
        queues: &[Queue],
        counts: &std::collections::HashMap<u64, usize>,
    ) -> bool {
        if !queues.iter().any(|q| q.id == self.selected) {
            self.selected = MAIN_QUEUE;
        }
        if self.edit.as_ref().map(|e| e.id) != Some(self.selected) {
            self.edit = queues.iter().find(|q| q.id == self.selected).cloned();
        }
        let mut close = false;
        let open = self.open;
        let out = modal(ctx, pal, Id::new("queue_dialog"), open, 660.0, tr("q.title"), |ui| {
            ui.horizontal_top(|ui| {
                // Queue list
                ui.vertical(|ui| {
                    ui.set_width(190.0);
                    for q in queues {
                        let (_, rect) = ui.allocate_space(vec2(190.0, 34.0));
                        let id = Id::new(("qd_item", q.id));
                        let resp = ui.interact(rect, id, Sense::click());
                        let count = counts.get(&q.id).copied().unwrap_or(0);
                        let spoken = format!("{}, {count}", q.display_name());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, self.selected == q.id, &spoken));
                        let sel = anim::bool_anim(ui.ctx(), id.with("s"), self.selected == q.id, 14.0);
                        let h = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
                        let painter = ui.painter();
                        painter.rect_filled(rect, 8.0, lerp_color(fade(pal.row_hover, h * 1.6), pal.accent_soft, sel));
                        paint_text(painter, pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, q.display_name(), 14.0, lerp_color(pal.text_dim, pal.text, sel.max(h)), 120.0);
                        paint_text(painter, pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, &count.to_string(), 12.0, pal.text_faint, 30.0);
                        if q.active {
                            widgets::dot(painter, pos2(rect.right() - 34.0, rect.center().y), 3.5, pal.success);
                        } else if q.schedule.enabled {
                            painter.text(pos2(rect.right() - 34.0, rect.center().y), Align2::CENTER_CENTER, "🕑", FontId::proportional(11.0), pal.text_faint);
                        }
                        if resp.clicked() {
                            self.selected = q.id;
                        }
                    }
                    ui.add_space(6.0);
                    if widgets::icon_text_button(ui, pal, widgets::Icon::Plus, tr("q.new"), Kind::Secondary, true).clicked() {
                        let n = queues.len() + 1;
                        self.selected = engine.add_queue(&trf("q.new_name", &[("n", &n)]));
                        self.edit = None;
                    }
                });
                ui.add_space(14.0);
                // Editor
                ui.vertical(|ui| {
                    let Some(edit) = self.edit.as_mut() else { return };
                    let live = queues.iter().find(|q| q.id == edit.id);
                    let active = live.is_some_and(|q| q.active);
                    let lbl_q_name = field_label(ui, pal, tr("q.name"));
                    let r = ui.add(input(&mut edit.name));
                    widgets::named(r, tr("q.name")).labelled_by(lbl_q_name.id);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr("q.at_once")).color(pal.text_dim));
                        widgets::named_slider(ui, &mut edit.max_concurrent, 1..=10, tr("q.at_once"), |s| s, |d| d);
                    });
                    // One limit shared by the queue's running downloads.
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new(tr("q.limit")).color(pal.text_dim));
                        ui.add_space(4.0);
                        let id = edit.id;
                        for (label, v) in [(tr("menu.limit_none").to_string(), 0), ("512 KB/s".into(), 512), ("2 MB/s".into(), 2048), ("10 MB/s".into(), 10240)] {
                            if widgets::chip(ui, pal, Id::new(("q_limit", id, v)), &label, edit.speed_limit_kbps == v).clicked() {
                                edit.speed_limit_kbps = v;
                            }
                        }
                        ui.add_space(4.0);
                        let mut kbps = edit.speed_limit_kbps;
                        let r = ui.add(
                            egui::DragValue::new(&mut kbps)
                                .range(0..=10_000_000)
                                .speed(16.0)
                                .custom_formatter(|v, _| if v < 1.0 { "—".into() } else { kbps_text(v) })
                                .custom_parser(|t| kbps_parse(t).or(Some(0.0))),
                        );
                        let r = widgets::named(r, tr("q.limit"));
                        if r.changed() {
                            edit.speed_limit_kbps = kbps;
                        }
                    })
                    .response
                    .on_hover_text(tr("q.limit_tip"));
                    ui.add_space(8.0);
                    toggle_row(ui, pal, tr("q.scheduler"), tr("q.scheduler_sub"), &mut edit.schedule.enabled);
                    let reveal = anim::bool_anim(ui.ctx(), Id::new(("sched_reveal", edit.id)), edit.schedule.enabled, 12.0);
                    ui.scope(|ui| {
                        ui.multiply_opacity(0.35 + 0.65 * reveal);
                        if !edit.schedule.enabled {
                            ui.disable();
                        }
                        let id = edit.id;
                        let sch = &mut edit.schedule;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr("q.start_at")).color(pal.text_dim));
                            time_edit(ui, &mut sch.start_h, &mut sch.start_m, tr("q.start_at"));
                            ui.add_space(10.0);
                            if widgets::chip(ui, pal, Id::new(("stop_at", id)), tr("q.stop_at"), sch.stop_enabled).clicked() {
                                sch.stop_enabled = !sch.stop_enabled;
                            }
                            ui.add_enabled_ui(sch.stop_enabled, |ui| time_edit(ui, &mut sch.stop_h, &mut sch.stop_m, tr("q.stop_at")));
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let days = ["day.mon", "day.tue", "day.wed", "day.thu", "day.fri", "day.sat", "day.sun"];
                            for (i, d) in days.iter().enumerate() {
                                if widgets::chip(ui, pal, Id::new(("day", id, i)), tr(d), sch.days[i]).clicked() {
                                    sch.days[i] = !sch.days[i];
                                }
                            }
                        });
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if active {
                            if widgets::icon_text_button(ui, pal, widgets::Icon::QueueStop, tr("q.stop"), Kind::Secondary, true).clicked() {
                                engine.stop_queue(edit.id);
                            }
                        } else if widgets::icon_text_button(ui, pal, widgets::Icon::QueuePlay, tr("q.start"), Kind::Primary, true).clicked() {
                            engine.start_queue(edit.id);
                        }
                        let deletable = edit.id != MAIN_QUEUE;
                        if widgets::button(ui, pal, tr("q.delete"), Kind::Ghost, deletable).clicked() {
                            engine.remove_queue(edit.id);
                            self.selected = MAIN_QUEUE;
                        }
                    });
                    if let Some(l) = live {
                        if l.name != edit.name
                            || l.max_concurrent != edit.max_concurrent
                            || l.schedule != edit.schedule
                            || l.speed_limit_kbps != edit.speed_limit_kbps
                        {
                            engine.update_queue(edit);
                        }
                    }
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, tr("q.done"), Kind::Primary, true).clicked() {
                        close = true;
                    }
                });
            });
        });
        self.visible = out.visible;
        close || close_requested(ctx, self.open, &out)
    }
}

fn time_edit(ui: &mut Ui, h: &mut u8, m: &mut u8, what: &str) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let r = ui.add(egui::DragValue::new(h).range(0..=23).custom_formatter(|n, _| format!("{:02}", n as u8)));
    widgets::named(r, &trf("a11y.hours", &[("what", &what)]));
    ui.label(":");
    let r = ui.add(egui::DragValue::new(m).range(0..=59).custom_formatter(|n, _| format!("{:02}", n as u8)));
    widgets::named(r, &trf("a11y.minutes", &[("what", &what)]));
}

// ---------------------------------------------------------------------------
// Delete confirmation
// ---------------------------------------------------------------------------

pub struct DeleteDialog {
    pub open: bool,
    pub visible: bool,
    pub ids: Vec<u64>,
    pub delete_files: bool,
}

impl DeleteDialog {
    pub fn new(ids: Vec<u64>) -> Self {
        Self { open: true, visible: true, ids, delete_files: false }
    }

    /// Some(true) = confirmed, Some(false) = cancelled.
    pub fn show(&mut self, ctx: &Context, pal: &Palette) -> Option<bool> {
        let mut res = None;
        let n = self.ids.len();
        let title = if n == 1 { tr("del.title_one").to_string() } else { trf("del.title_n", &[("n", &n)]) };
        let open = self.open;
        let out = modal(ctx, pal, Id::new("delete_dialog"), open, 440.0, &title, |ui| {
            ui.label(RichText::new(tr("del.body")).color(pal.text_dim));
            ui.add_space(10.0);
            toggle_row(ui, pal, tr("del.files"), tr("del.files_sub"), &mut self.delete_files);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = tr(if self.delete_files { "del.delete_files" } else { "del.remove" });
                    if widgets::button(ui, pal, label, Kind::Danger, true).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        res = Some(true);
                    }
                    if widgets::button(ui, pal, tr("del.cancel"), Kind::Ghost, true).clicked() {
                        res = Some(false);
                    }
                });
            });
        });
        self.visible = out.visible;
        if close_requested(ctx, self.open, &out) {
            res = Some(false);
        }
        if !self.open {
            return None;
        }
        res
    }
}

// ---------------------------------------------------------------------------
// Refresh link
// ---------------------------------------------------------------------------

/// What the refresh dialog ended with.
pub enum RefreshOutcome {
    Cancelled,
    Resumed(String),
    Restarted(String),
}

/// Gives a stopped or failed download a new link (for links that expire) and continues it if
/// the new link is the same file.
pub struct RefreshDialog {
    pub open: bool,
    pub visible: bool,
    id: u64,
    name: String,
    url: String,
    check: Arc<Mutex<crate::engine::LinkCheck>>,
    focused: bool,
    /// The check result shown last frame (to notice a new one).
    last: crate::engine::LinkCheck,
}

impl RefreshDialog {
    pub fn new(id: u64, name: String, url: String) -> Self {
        Self {
            open: true,
            visible: true,
            id,
            name,
            url,
            check: Arc::new(Mutex::new(crate::engine::LinkCheck::Idle)),
            focused: false,
            last: crate::engine::LinkCheck::Idle,
        }
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette, engine: &Engine) -> Option<RefreshOutcome> {
        use crate::engine::LinkCheck;
        let state = self.check.lock().clone();
        if state == LinkCheck::Resumed {
            // Reported once; the dialog then just animates closed.
            *self.check.lock() = LinkCheck::Idle;
            self.open = false;
            return Some(RefreshOutcome::Resumed(self.name.clone()));
        }
        // A failed check puts the cursor back in the link field (Enter took it away).
        let refocus = state != self.last && matches!(state, LinkCheck::Different { .. } | LinkCheck::NotResumable | LinkCheck::Failed(_));
        self.last = state.clone();
        let mut res = None;
        let open = self.open;
        let out = modal(ctx, pal, Id::new("refresh_dialog"), open, 500.0, tr("ref.title"), |ui| {
            ui.label(RichText::new(trf("ref.body", &[("name", &self.name)])).color(pal.text_dim));
            ui.add_space(10.0);
            let lbl_ref_link = field_label(ui, pal, tr("ref.link"));
            let edit = widgets::named(ui.add(input(&mut self.url).desired_width(ui.available_width())), tr("ref.link")).labelled_by(lbl_ref_link.id);
            if !self.focused || refocus {
                edit.request_focus();
                self.focused = true;
            }
            ui.add_space(6.0);
            let (msg, col) = match &state {
                LinkCheck::Checking => (tr("ref.checking").to_string(), pal.text_dim),
                LinkCheck::Different { new_size, old_size } => {
                    let fmt = |s: &Option<u64>| s.map(crate::util::format_size).unwrap_or_else(|| tr("list.unknown").to_string());
                    (trf("ref.different", &[("new", &fmt(new_size)), ("old", &fmt(old_size))]), pal.danger)
                }
                LinkCheck::NotResumable => (tr("ref.no_resume").to_string(), pal.danger),
                LinkCheck::Failed(e) => (trf("ref.failed", &[("error", e)]), pal.danger),
                _ => (String::new(), pal.text_dim),
            };
            if !msg.is_empty() {
                ui.label(RichText::new(msg).size(12.0).color(col));
            }
            ui.add_space(12.0);
            let url = self.url.trim().to_string();
            let can = !url.is_empty() && state != LinkCheck::Checking;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    if widgets::button(ui, pal, tr("ref.check"), Kind::Primary, can).clicked() || (enter && can) {
                        engine.refresh_link(self.id, url.clone(), self.check.clone());
                    }
                    if matches!(state, LinkCheck::Different { .. } | LinkCheck::NotResumable)
                        && widgets::button(ui, pal, tr("ref.restart"), Kind::Secondary, can).clicked()
                    {
                        engine.replace_link(self.id, url.clone());
                        res = Some(RefreshOutcome::Restarted(self.name.clone()));
                    }
                    if widgets::button(ui, pal, tr("del.cancel"), Kind::Ghost, true).clicked() {
                        res = Some(RefreshOutcome::Cancelled);
                    }
                });
            });
        });
        self.visible = out.visible;
        if close_requested(ctx, self.open, &out) && res.is_none() {
            res = Some(RefreshOutcome::Cancelled);
        }
        if res.is_some() {
            self.open = false;
        }
        res
    }
}

// ---------------------------------------------------------------------------
// Close: minimize to tray or quit
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    Tray,
    Quit,
    Cancel,
}

pub struct CloseDialog {
    pub open: bool,
    pub visible: bool,
    /// Save the choice so the dialog doesn't come back.
    pub remember: bool,
}

impl CloseDialog {
    pub fn new() -> Self {
        Self { open: true, visible: true, remember: true }
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette, active_downloads: usize) -> Option<CloseChoice> {
        let mut res = None;
        let open = self.open;
        let out = modal(ctx, pal, Id::new("close_dialog"), open, 460.0, tr("close.title"), |ui| {
            ui.label(RichText::new(tr("close.body")).color(pal.text_dim));
            if active_downloads > 0 {
                ui.add_space(4.0);
                let text = if active_downloads == 1 { tr("close.active_one").to_string() } else { trf("close.active", &[("n", &active_downloads)]) };
                ui.label(RichText::new(text).size(12.0).color(pal.warning));
            }
            ui.add_space(10.0);
            toggle_row(ui, pal, tr("close.remember"), tr("close.remember_sub"), &mut self.remember);
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, tr("close.tray"), Kind::Primary, true).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        res = Some(CloseChoice::Tray);
                    }
                    if widgets::button(ui, pal, tr("close.quit"), Kind::Secondary, true).clicked() {
                        res = Some(CloseChoice::Quit);
                    }
                    if widgets::button(ui, pal, tr("close.cancel"), Kind::Ghost, true).clicked() {
                        res = Some(CloseChoice::Cancel);
                    }
                });
            });
        });
        self.visible = out.visible;
        if close_requested(ctx, self.open, &out) {
            res = Some(CloseChoice::Cancel);
        }
        if !self.open {
            return None;
        }
        res
    }
}

// ---------------------------------------------------------------------------
// Download usage (opened from the line under the logo)
// ---------------------------------------------------------------------------

pub struct UsageDialog {
    pub open: bool,
    pub visible: bool,
    /// 0: last 7 days, 1: last 30 days, 2: last 12 months.
    range: usize,
    /// When the chart last (re)started its grow-in.
    grown_at: Option<f64>,
}

impl UsageDialog {
    pub fn new() -> Self {
        Self { open: true, visible: true, range: 1, grown_at: None }
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette, engine: &Engine) {
        let now = ctx.input(|i| i.time);
        let (today, month) = engine.usage();
        // One bar per day, or per month for the year view: (label for the hover card, short
        // axis label, bytes).
        let bars: Vec<(String, String, u64)> = if self.range == 2 {
            engine
                .usage_months(12)
                .into_iter()
                .map(|((y, m), v)| {
                    let d = chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_default();
                    (d.format("%B %Y").to_string(), d.format("%b").to_string(), v)
                })
                .collect()
        } else {
            let n = if self.range == 0 { 7 } else { 30 };
            engine
                .usage_days(n)
                .into_iter()
                .map(|(d, v)| (d.format("%a, %b %-d").to_string(), d.format(if n == 7 { "%a" } else { "%b %-d" }).to_string(), v))
                .collect()
        };
        let total: u64 = bars.iter().map(|b| b.2).sum();
        let avg = total / bars.len().max(1) as u64;
        let grown_at = *self.grown_at.get_or_insert(now);
        let mut close = false;
        let mut range = self.range;
        let out = modal(ctx, pal, Id::new("usage_dialog"), self.open, 620.0, tr("usage.title"), |ui| {
            // Range switch.
            ui.horizontal(|ui| {
                for (i, key) in ["usage.r7", "usage.r30", "usage.r12"].into_iter().enumerate() {
                    if widgets::chip(ui, pal, Id::new(("usage_range", i)), tr(key), range == i).clicked() {
                        range = i;
                    }
                }
            });
            ui.add_space(12.0);

            // Totals: today, this month, the average and the total of the range shown.
            let gap = 10.0;
            let w = (ui.available_width() - gap * 3.0) / 4.0;
            let avg_label = if range == 2 { tr("usage.avg_month") } else { tr("usage.avg_day") };
            let total_label = [tr("usage.r7"), tr("usage.r30"), tr("usage.r12")][range];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (i, (label, v)) in [(tr("usage.today"), today), (tr("usage.month"), month), (avg_label, avg), (total_label, total)].into_iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 66.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(r, 10.0, pal.surface2);
                    p.rect_stroke(r, 10.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);
                    // A thin accent edge marks the range total.
                    if i == 3 {
                        p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 10.0), vec2(3.0, r.height() - 20.0)), 2.0, pal.accent);
                    }
                    paint_text(p, pos2(r.left() + 14.0, r.top() + 20.0), Align2::LEFT_CENTER, label, 12.0, pal.text_dim, w - 24.0);
                    widgets::rolling_text(p, ui.ctx(), Id::new(("usage_tile", i)), pos2(r.left() + 14.0, r.top() + 32.0), &util::format_size(v), egui::FontId::proportional(20.0), pal.text);
                }
            });
            ui.add_space(14.0);

            // The chart: gridlines with sizes, the bars (they grow in when the page opens or the
            // range changes), a dashed average line, and a card for the bar under the pointer.
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::hover());
            let p = ui.painter().with_clip_rect(rect.expand(4.0));
            let axis_w = 58.0;
            let chart = Rect::from_min_max(pos2(rect.left() + axis_w, rect.top() + 8.0), pos2(rect.right(), rect.bottom() - 22.0));
            let max = bars.iter().map(|b| b.2).max().unwrap_or(0).max(1) as f32;
            for k in 0..=2 {
                let f = k as f32 / 2.0;
                let y = chart.bottom() - f * chart.height();
                let col = if k == 0 { pal.border } else { fade(pal.border, 0.6) };
                p.hline(chart.x_range(), y.round() + 0.5, Stroke::new(1.0f32, col));
                if k > 0 && total > 0 {
                    paint_text(&p, pos2(rect.left(), y), Align2::LEFT_CENTER, &util::format_size((max * f) as u64), 11.0, pal.text_faint, axis_w - 6.0);
                }
            }
            let n = bars.len().max(1);
            let slot = chart.width() / n as f32;
            let hover_x = resp.hover_pos().filter(|h| chart.expand2(vec2(0.0, 20.0)).contains(*h)).map(|h| h.x);
            let mut hovered = None;
            let anim_on = anim::enabled();
            for (i, (_, _, v)) in bars.iter().enumerate() {
                let x = chart.left() + i as f32 * slot;
                let on = hover_x.is_some_and(|hx| hx >= x && hx < x + slot);
                if on {
                    hovered = Some(i);
                }
                if on {
                    p.rect_filled(Rect::from_min_max(pos2(x + 1.0, chart.top()), pos2(x + slot - 1.0, chart.bottom())), 4.0, fade(pal.row_hover, 1.6));
                }
                if *v == 0 {
                    // An empty day is a small dot on the baseline, so gaps read as "nothing".
                    p.circle_filled(pos2(x + slot / 2.0, chart.bottom() - 2.0), 1.5, fade(pal.text_faint, 0.6));
                    continue;
                }
                // Grow in, left to right, over about half a second.
                let delay = i as f64 * 0.012;
                let g = if anim_on { anim::ease_out_cubic(((now - grown_at - delay) / 0.45).clamp(0.0, 1.0) as f32) } else { 1.0 };
                let h = (*v as f32 / max * chart.height()).max(3.0) * g;
                let bw = (slot * 0.62).clamp(3.0, 28.0);
                let cx = x + slot / 2.0;
                let bar = Rect::from_min_max(pos2(cx - bw / 2.0, chart.bottom() - h), pos2(cx + bw / 2.0, chart.bottom()));
                let last = i + 1 == bars.len();
                let col = if on || last { pal.accent } else { lerp_color(pal.accent, pal.surface, 0.35) };
                let r = (bw / 2.0).min(4.0) as u8;
                p.rect_filled(bar, egui::CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, col);
            }
            if anim_on && now - grown_at < 0.45 + n as f64 * 0.012 {
                ctx.request_repaint();
            }
            // Average: dashed line across the chart.
            if total > 0 {
                let y = chart.bottom() - avg as f32 / max * chart.height();
                let dash = 6.0;
                let mut x = chart.left();
                while x < chart.right() {
                    p.line_segment([pos2(x, y), pos2((x + dash).min(chart.right()), y)], Stroke::new(1.0f32, fade(pal.text_dim, 0.7)));
                    x += dash * 2.0;
                }
            } else {
                paint_text(&p, chart.center(), Align2::CENTER_CENTER, tr("usage.empty_range"), 14.0, pal.text_faint, chart.width());
            }
            // Axis labels: first, middle and last bar (every bar in the 7-day view).
            let label_at = |i: usize| bars.len() <= 7 || i == 0 || i + 1 == bars.len() || i == bars.len() / 2;
            for (i, (_, short, _)) in bars.iter().enumerate() {
                if label_at(i) {
                    let x = chart.left() + (i as f32 + 0.5) * slot;
                    let text = if i + 1 == bars.len() && range != 2 { tr("usage.today") } else { short.as_str() };
                    paint_text(&p, pos2(x, rect.bottom() - 8.0), Align2::CENTER_CENTER, text, 11.0, pal.text_faint, slot.max(60.0));
                }
            }
            // Hover card.
            if let Some(i) = hovered {
                let (long, _, v) = &bars[i];
                let x = chart.left() + (i as f32 + 0.5) * slot;
                let title = p.layout_no_wrap(long.clone(), egui::FontId::proportional(12.0), pal.text_dim);
                let value = p.layout_no_wrap(util::format_size(*v), egui::FontId::proportional(14.0), pal.text);
                let w = title.size().x.max(value.size().x) + 20.0;
                let card = Rect::from_min_size(pos2((x - w / 2.0).clamp(chart.left(), chart.right() - w), chart.top()), vec2(w, 44.0));
                p.rect_filled(card.translate(vec2(0.0, 2.0)), 8.0, fade(pal.shadow, 0.5));
                p.rect_filled(card, 8.0, pal.surface);
                p.rect_stroke(card, 8.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);
                p.galley(card.min + vec2(10.0, 6.0), title, pal.text_dim);
                p.galley(card.min + vec2(10.0, 22.0), value, pal.text);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("usage.note")).size(12.0).color(pal.text_faint));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, tr("set.done"), Kind::Primary, true).clicked() {
                        close = true;
                    }
                });
            });
        });
        if range != self.range {
            self.range = range;
            self.grown_at = Some(now);
        }
        self.visible = out.visible;
        if close || close_requested(ctx, self.open, &out) {
            self.open = false;
        }
    }
}

/// The changelog in Settings → About: each release's "What's new" part, as plain text.
fn release_notes(ui: &mut Ui, pal: &Palette, state: &ReleasesState) {
    let notes = match state {
        ReleasesState::Loading => {
            ui.label(RichText::new(tr("about.changelog_loading")).color(pal.text_dim));
            return;
        }
        ReleasesState::Failed => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("about.changelog_failed")).color(pal.text_dim));
                if link(ui, pal, tr("about.changelog_open")).clicked() {
                    let _ = open::that(format!("{REPO_URL}/releases"));
                }
            });
            return;
        }
        ReleasesState::Done(n) => n,
    };
    egui::Frame::new().fill(pal.surface2).stroke(Stroke::new(1.0f32, pal.border)).corner_radius(10.0).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (i, note) in notes.iter().enumerate() {
            if i > 0 {
                ui.add_space(12.0);
            }
            ui.horizontal(|ui| {
                let current = note.version == env!("CARGO_PKG_VERSION");
                ui.label(RichText::new(format!("ByteRush {}", note.version)).size(15.0).color(pal.text));
                ui.label(RichText::new(&note.date).size(12.0).color(pal.text_faint));
                if current {
                    ui.label(RichText::new(tr("about.changelog_current")).size(12.0).color(pal.accent));
                }
            });
            for (kind, text) in release_lines(&note.body) {
                match kind {
                    LineKind::Heading => {
                        ui.add_space(4.0);
                        ui.label(RichText::new(text).size(12.5).strong().color(pal.text));
                    }
                    LineKind::Bullet => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("•").color(pal.text_faint));
                            ui.label(RichText::new(text).size(12.5).color(pal.text_dim));
                        });
                    }
                    LineKind::Text => {
                        ui.label(RichText::new(text).size(12.5).color(pal.text_dim));
                    }
                }
            }
        }
        ui.add_space(8.0);
        if link(ui, pal, tr("about.changelog_open")).clicked() {
            let _ = open::that(format!("{REPO_URL}/releases"));
        }
    });
}

#[derive(Debug, PartialEq)]
enum LineKind {
    Heading,
    Bullet,
    Text,
}

/// Release notes (GitHub Markdown) as plain lines: only the "What's new" part when there is
/// one (the rest is install instructions), without images, links' URLs or emphasis marks.
fn release_lines(body: &str) -> Vec<(LineKind, String)> {
    let body = match body.find("## What's new") {
        Some(i) => &body[i + "## What's new".len()..],
        None => body,
    };
    let plain = |s: &str| -> String {
        // [text](url) -> text
        let mut out = String::new();
        let mut rest = s;
        while let Some(open) = rest.find('[') {
            match (rest[open..].find("]("), rest[open..].find(')')) {
                (Some(mid), Some(close)) if mid < close => {
                    out.push_str(&rest[..open]);
                    out.push_str(&rest[open + 1..open + mid]);
                    rest = &rest[open + close + 1..];
                }
                _ => break,
            }
        }
        out.push_str(rest);
        out.replace("**", "").replace('`', "").trim().to_string()
    };
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("![") && !l.starts_with('>'))
        .map(|l| {
            if let Some(h) = l.strip_prefix("### ").or_else(|| l.strip_prefix("## ")) {
                (LineKind::Heading, plain(h))
            } else if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                (LineKind::Bullet, plain(b))
            } else if l.starts_with("**") && l.ends_with("**") && l.len() > 4 {
                (LineKind::Heading, plain(l))
            } else {
                (LineKind::Text, plain(l))
            }
        })
        .collect()
}

#[cfg(test)]
mod release_notes_tests {
    use super::*;

    #[test]
    fn keeps_whats_new_as_plain_lines() {
        let body = "Intro line.\n\n## Install\n\nDownload it.\n\n## What's new\n\n**Downloads**\n- **Refresh link…**: see the [README](https://x/y).\n- `code` here\n\n![shot](https://x/s.png)\n";
        assert_eq!(
            release_lines(body),
            vec![
                (LineKind::Heading, "Downloads".to_string()),
                (LineKind::Bullet, "Refresh link…: see the README.".to_string()),
                (LineKind::Bullet, "code here".to_string()),
            ]
        );
    }
}

// ---------------------------------------------------------------------------
// Keyboard shortcuts (Ctrl+/ or ?)
// ---------------------------------------------------------------------------

pub struct ShortcutsDialog {
    pub open: bool,
    pub visible: bool,
}

impl ShortcutsDialog {
    pub fn new() -> Self {
        Self { open: true, visible: true }
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette) {
        const ROWS: [(&str, &str); 18] = [
            ("Ctrl+N", "keys.add"),
            ("Ctrl+V", "keys.paste"),
            ("Ctrl+F", "keys.search"),
            ("Ctrl+A", "keys.select_all"),
            ("↑  ↓  Home  End  PgUp  PgDn", "keys.move"),
            ("Shift + ↑ ↓", "keys.extend"),
            ("Enter", "keys.enter"),
            ("Space", "keys.space"),
            ("Ctrl+C", "keys.copy"),
            ("Del", "keys.remove"),
            ("Shift+Del", "keys.delete"),
            ("Ctrl+Enter", "keys.start"),
            ("Ctrl+,", "keys.settings"),
            ("Ctrl+D", "keys.details"),
            ("Ctrl+Q", "keys.queues"),
            ("Ctrl +   Ctrl −   Ctrl 0", "keys.zoom"),
            ("Esc", "keys.esc"),
            ("F1   ?", "keys.help"),
        ];
        let mut close = false;
        let out = modal(ctx, pal, Id::new("keys_dialog"), self.open, 560.0, tr("keys.title"), |ui| {
            egui::Grid::new("keys_grid").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                for (keys, what) in ROWS {
                    egui::Frame::new()
                        .fill(pal.surface2)
                        .stroke(Stroke::new(1.0f32, pal.border))
                        .corner_radius(6.0)
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| ui.label(RichText::new(keys).size(12.0).color(pal.text)));
                    ui.label(RichText::new(tr(what)).size(14.0).color(pal.text_dim));
                    ui.end_row();
                }
            });
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button(ui, pal, tr("set.done"), Kind::Primary, true).clicked() {
                    close = true;
                }
            });
        });
        self.visible = out.visible;
        if close || close_requested(ctx, self.open, &out) {
            self.open = false;
        }
    }
}
