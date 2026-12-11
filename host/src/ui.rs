//! VR home screen (egui). All visible text is polite Japanese.
use crate::apps::AppEntry;
use crate::render::fov_v_deg;
use crate::state::{Settings, Stats};
use egui::{epaint::StrokeKind, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Layout, RichText, Sense, Stroke, TextStyle, UiBuilder, Vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Library,
    Settings,
    Status,
}
pub const PAGES: [Page; 4] = [Page::Home, Page::Library, Page::Settings, Page::Status];

impl Page {
    fn label(self) -> &'static str {
        match self {
            Page::Home => "ホーム",
            Page::Library => "ライブラリ",
            Page::Settings => "設定",
            Page::Status => "ステータス",
        }
    }
}

#[derive(Default)]
pub struct Actions {
    pub recenter: bool,
    pub restart_encoder: bool,
    pub launch: Option<usize>,
    pub toggle_steamvr: bool,
    pub settings_changed: bool,
}

pub struct UiState {
    pub page: Page,
    pub settings: Settings,
    pub apps: Vec<AppEntry>,
    pub toast: Option<(String, Instant)>,
    pub cursor: egui::Pos2,
}

const ACCENT: Color32 = Color32::from_rgb(120, 160, 255);
const TEXT_DIM: Color32 = Color32::from_rgb(160, 170, 200);

pub fn setup(ctx: &egui::Context) {
    // Japanese font: use a system font if available.
    let candidates: [(&str, u32); 9] = [
        ("C:\\Windows\\Fonts\\YuGothM.ttc", 0),
        ("C:\\Windows\\Fonts\\meiryo.ttc", 0),
        ("C:\\Windows\\Fonts\\msgothic.ttc", 0),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
        ("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc", 0),
        ("/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf", 0),
        ("/usr/share/fonts/truetype/fonts-japanese-gothic.ttf", 0),
        ("/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc", 0),
        ("./font.ttf", 0),
    ];
    let mut fonts = FontDefinitions::default();
    let mut loaded = false;
    for (path, idx) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fd = FontData::from_owned(bytes);
            fd.index = idx;
            fonts.font_data.insert("jp".into(), Arc::new(fd));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.get_mut(&fam).unwrap().insert(0, "jp".into());
            }
            println!("[ui] font: {path}");
            loaded = true;
            break;
        }
    }
    if !loaded {
        eprintln!("[ui] 日本語フォントが見つかりません (font.ttf を exe の隣に置いてください)");
    }
    ctx.set_fonts(fonts);
    ctx.set_pixels_per_point(crate::render::PANEL_PPP);

    let mut v = egui::Visuals::dark();
    v.window_fill = Color32::TRANSPARENT;
    v.panel_fill = Color32::TRANSPARENT;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 150, 255, 40));
    v.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
    v.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(120, 160, 255, 70);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(120, 160, 255, 70);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    v.selection.bg_fill = ACCENT;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(14.0, 14.0);
        s.spacing.button_padding = Vec2::new(18.0, 10.0);
        s.spacing.slider_width = 380.0;
        s.spacing.interact_size = Vec2::new(40.0, 40.0);
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(40.0));
        s.text_styles.insert(TextStyle::Body, FontId::proportional(24.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(24.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(18.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(22.0));
    });
}

impl UiState {
    pub fn new(settings: Settings, apps: Vec<AppEntry>) -> Self {
        UiState { page: Page::Home, settings, apps, toast: None, cursor: egui::pos2(640.0, 360.0) }
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    pub fn cycle_page(&mut self, dir: i32) {
        let i = PAGES.iter().position(|p| *p == self.page).unwrap_or(0) as i32;
        self.page = PAGES[((i + dir).rem_euclid(PAGES.len() as i32)) as usize];
    }

    pub fn draw(&mut self, ctx: &egui::Context, stats: &Stats, client: Option<String>, pad: bool) -> Actions {
        let mut act = Actions::default();
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
            let outer = ui.max_rect().shrink(18.0);
            let p = ui.painter();
            p.rect_filled(outer, CornerRadius::same(34), Color32::from_rgba_unmultiplied(12, 16, 34, 236));
            p.rect_stroke(
                outer,
                CornerRadius::same(34),
                Stroke::new(2.0, Color32::from_rgba_unmultiplied(120, 150, 255, 90)),
                StrokeKind::Inside,
            );
            let inner = outer.shrink2(Vec2::new(40.0, 26.0));
            let top_rect = egui::Rect::from_min_size(inner.min, Vec2::new(inner.width(), 64.0));
            let dock_rect = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - 112.0), inner.max);
            let content_rect = egui::Rect::from_min_max(
                egui::pos2(inner.left(), top_rect.bottom() + 6.0),
                egui::pos2(inner.right(), dock_rect.top() - 8.0),
            );
            ui.scope_builder(UiBuilder::new().max_rect(top_rect), |ui| self.top_bar(ui, stats, &client));
            ui.scope_builder(UiBuilder::new().max_rect(content_rect), |ui| {
                ui.set_clip_rect(content_rect);
                match self.page {
                    Page::Home => self.page_home(ui, &mut act),
                    Page::Library => self.page_library(ui, &mut act),
                    Page::Settings => self.page_settings(ui, &mut act),
                    Page::Status => self.page_status(ui, stats, &client),
                }
            });
            ui.scope_builder(UiBuilder::new().max_rect(dock_rect), |ui| self.dock(ui, &mut act, pad));
        });

        // toast
        if let Some((msg, t)) = &self.toast {
            if t.elapsed() < Duration::from_secs(3) {
                egui::Area::new(egui::Id::new("toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -130.0))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(40, 50, 90, 245))
                            .corner_radius(CornerRadius::same(18))
                            .inner_margin(egui::Margin::symmetric(26, 14))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg.as_str()).size(24.0));
                            });
                    });
            } else {
                self.toast = None;
            }
        }

        // gamepad cursor (drawn on top)
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("cursor")));
        painter.circle_filled(self.cursor, 11.0, Color32::from_rgba_unmultiplied(255, 255, 255, 235));
        painter.circle_stroke(self.cursor, 11.0, Stroke::new(2.5, Color32::from_rgb(40, 60, 120)));
        act
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, stats: &Stats, client: &Option<String>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("VROS").size(46.0).strong().color(ACCENT));
            ui.label(RichText::new(self.page.label()).size(28.0).color(TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (txt, col) = match client {
                    Some(_) => (format!("接続中   エンコード {:.0} ms   {:.0} Mbps", stats.encode_ms, stats.mbps), Color32::from_rgb(110, 220, 150)),
                    None => ("iPhoneの接続を待っています".to_string(), Color32::from_rgb(240, 190, 90)),
                };
                ui.label(RichText::new(txt).size(22.0).color(col));
            });
        });
    }

    fn dock(&mut self, ui: &mut egui::Ui, act: &mut Actions, pad: bool) {
        if pad {
            ui.label(RichText::new("左スティック: カーソル    A: 決定    LB/RB: ページ切替    Y: パススルー    Start: 正面リセット    Back: SteamVRモード").size(17.0).color(TEXT_DIM));
        } else {
            ui.label(RichText::new("ゲームパッドが見つかりません。USBまたはBluetoothで接続してください。").size(17.0).color(Color32::from_rgb(240, 190, 90)));
        }
        ui.horizontal(|ui| {
            for p in PAGES {
                let sel = self.page == p;
                let b = egui::Button::new(RichText::new(p.label()).size(24.0).color(if sel { Color32::WHITE } else { Color32::from_rgb(210, 220, 245) }))
                    .min_size(Vec2::new(140.0, 54.0))
                    .corner_radius(CornerRadius::same(28))
                    .fill(if sel { Color32::from_rgba_unmultiplied(120, 160, 255, 120) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 18) });
                if ui.add(b).clicked() {
                    self.page = p;
                }
            }
            ui.add_space(16.0);
            let pt = self.settings.passthrough;
            let b = egui::Button::new(RichText::new(if pt { "パススルー: オン" } else { "パススルー: オフ" }).size(24.0))
                .min_size(Vec2::new(230.0, 54.0))
                .corner_radius(CornerRadius::same(28))
                .fill(if pt { Color32::from_rgba_unmultiplied(80, 200, 140, 120) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 18) });
            if ui.add(b).clicked() {
                self.settings.passthrough = !pt;
                act.settings_changed = true;
            }
            let b = egui::Button::new(RichText::new("正面リセット").size(24.0)).min_size(Vec2::new(170.0, 54.0)).corner_radius(CornerRadius::same(28));
            if ui.add(b).clicked() {
                act.recenter = true;
                self.toast("正面を合わせました");
            }
        });
    }

    fn tile(&self, ui: &mut egui::Ui, size: Vec2, title: &str, sub: &str, hue: u8) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let hovered = resp.hovered();
        let base = Color32::from_rgb(40 + hue / 6, 52 + hue / 8, 110 + hue / 4);
        let fill = if hovered { Color32::from_rgb(base.r() + 30, base.g() + 30, base.b() + 40) } else { base };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(26), fill);
        if hovered {
            p.rect_stroke(rect, CornerRadius::same(26), Stroke::new(3.0, Color32::WHITE), StrokeKind::Inside);
        }
        let first: String = title.chars().next().map(|c| c.to_string()).unwrap_or_default();
        p.text(rect.left_top() + Vec2::new(26.0, 14.0), egui::Align2::LEFT_TOP, first, FontId::proportional(64.0), Color32::from_rgba_unmultiplied(255, 255, 255, 110));
        let wrap = size.x - 44.0;
        let g_sub = p.layout(sub.to_string(), FontId::proportional(16.0), Color32::from_rgb(200, 210, 240), wrap);
        let g_title = p.layout(title.to_string(), FontId::proportional(24.0), Color32::WHITE, wrap);
        let mut y = rect.bottom() - 14.0;
        if !sub.is_empty() {
            y -= g_sub.size().y;
            p.galley(egui::pos2(rect.left() + 22.0, y), g_sub, Color32::WHITE);
            y -= 4.0;
        }
        y -= g_title.size().y;
        p.galley(egui::pos2(rect.left() + 22.0, y), g_title, Color32::WHITE);
        resp
    }

    fn page_home(&mut self, ui: &mut egui::Ui, act: &mut Actions) {
        ui.label(RichText::new("ようこそ").size(44.0).strong());
        ui.label(RichText::new("ゲームパッドの左スティックでカーソルを動かし、Aボタンで選択できます。").size(24.0).color(TEXT_DIM));
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for (i, app) in self.apps.clone().iter().enumerate().take(4) {
                if self.tile(ui, Vec2::new(270.0, 170.0), &app.name, &app.note, (i * 50) as u8).clicked() {
                    act.launch = Some(i);
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let sv = self.settings.steamvr_mode;
            let b = egui::Button::new(RichText::new(if sv { "SteamVRモード: オン" } else { "SteamVRモード: オフ(Quest互換)" }).size(24.0))
                .min_size(Vec2::new(460.0, 56.0))
                .corner_radius(CornerRadius::same(28))
                .fill(if sv { Color32::from_rgba_unmultiplied(80, 200, 140, 120) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 18) });
            if ui.add(b).clicked() {
                act.toggle_steamvr = true;
            }
            ui.label(RichText::new("オンにするとSteamVRの映像をそのまま配信します。").size(20.0).color(TEXT_DIM));
        });
    }

    fn page_library(&mut self, ui: &mut egui::Ui, act: &mut Actions) {
        if self.apps.is_empty() {
            ui.label("アプリがありません。apps.json に追加してください。");
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, app) in self.apps.clone().iter().enumerate() {
                    if self.tile(ui, Vec2::new(270.0, 170.0), &app.name, &app.note, (i * 37) as u8).clicked() {
                        act.launch = Some(i);
                    }
                }
            });
        });
    }

    fn page_settings(&mut self, ui: &mut egui::Ui, act: &mut Actions) {
        let s = &mut self.settings;
        let toast = &mut self.toast;
        let mut ch = false;
        ui.spacing_mut().slider_width = 200.0;
        ui.spacing_mut().item_spacing = Vec2::new(12.0, 9.0);
        ui.columns(2, |cols| {
            egui::Grid::new("set_l").num_columns(2).spacing([20.0, 9.0]).show(&mut cols[0], |ui| {
                ui.label("瞳孔間距離 (IPD)");
                ch |= ui.add(egui::Slider::new(&mut s.ipd_mm, 50.0..=78.0).suffix(" mm")).changed();
                ui.end_row();
                ui.label("視野角 (水平)");
                ch |= ui.add(egui::Slider::new(&mut s.fov_h_deg, 80.0..=120.0).suffix(" °")).changed();
                ui.end_row();
                ui.label("ホーム画面の距離");
                ch |= ui.add(egui::Slider::new(&mut s.panel_dist, 1.0..=4.0).suffix(" m")).changed();
                ui.end_row();
                ui.label("ホーム画面の大きさ");
                ch |= ui.add(egui::Slider::new(&mut s.panel_width, 1.2..=4.5).suffix(" m")).changed();
                ui.end_row();
                ui.label("ホーム画面の高さ");
                ch |= ui.add(egui::Slider::new(&mut s.panel_y, -0.8..=0.8).suffix(" m")).changed();
                ui.end_row();
            });
            egui::Grid::new("set_r").num_columns(2).spacing([20.0, 9.0]).show(&mut cols[1], |ui| {
                ui.label("パススルーの距離");
                ch |= ui.add(egui::Slider::new(&mut s.passthrough_dist, 1.5..=10.0).suffix(" m")).changed();
                ui.end_row();
                ui.label("ビットレート");
                ch |= ui.add(egui::Slider::new(&mut s.bitrate_mbps, 10..=150).suffix(" Mbps")).changed();
                ui.end_row();
                ui.label("エンコーダー");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.spacing_mut().button_padding.x = 8.0;
                    for (k, label) in [("auto", "自動"), ("amf", "AMD"), ("nvenc", "NV"), ("qsv", "Intel"), ("x264", "CPU")] {
                        if ui.selectable_label(s.encoder == k, label).clicked() {
                            s.encoder = k.into();
                            ch = true;
                        }
                    }
                });
                ui.end_row();
                ui.label("");
                if ui.add(egui::Button::new("設定を反映して再起動").min_size(Vec2::new(280.0, 48.0))).clicked() {
                    act.restart_encoder = true;
                    *toast = Some(("エンコーダーを再起動します".into(), Instant::now()));
                }
                ui.end_row();
            });
        });
        if ch {
            act.settings_changed = true;
        }
        ui.label(RichText::new(format!("視野角 (垂直) {:.0}°  /  解像度 1920×1080 (片目 960×1080)  /  60fps  /  ビットレートとエンコーダーは再起動で反映されます", fov_v_deg(s.fov_h_deg))).size(17.0).color(TEXT_DIM));
    }

    fn page_status(&mut self, ui: &mut egui::Ui, st: &Stats, client: &Option<String>) {
        egui::Grid::new("status").num_columns(2).spacing([60.0, 12.0]).show(ui, |ui| {
            let mut row = |k: &str, v: String| {
                ui.label(RichText::new(k).color(TEXT_DIM));
                ui.label(v);
                ui.end_row();
            };
            row("iPhone", client.clone().unwrap_or_else(|| "未接続".into()));
            row("エンコーダー", st.encoder.clone());
            row("描画時間", format!("{:.1} ms", st.render_ms));
            row("読み出し時間", format!("{:.1} ms", st.readback_ms));
            row("エンコード遅延", format!("{:.1} ms", st.encode_ms));
            row("フレームサイズ", format!("{:.0} KB", st.frame_kb));
            row("送信ビットレート", format!("{:.1} Mbps", st.mbps));
            row("送信フレームレート", format!("{:.0} fps", st.fps));
            row("姿勢データ", format!("{:.0} Hz (最新 {:.0} ms 前)", st.pose_hz, st.pose_age_ms));
            row("カメラ映像", format!("{:.0} fps", st.cam_fps));
        });
    }
}
