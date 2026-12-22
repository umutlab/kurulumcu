//! Arayüz. winget ve indirme işleri arka plan iş parçacıklarında çalışır, sonuçlar kanaldan gelir.

use crate::catalog::{App, Catalog, fold};
use crate::queue::{self, Job, Method, Status};
use crate::theme::{Palette, palette, semibold};
use crate::winget::{Action, Upgrades, Winget};
use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Açıklamalar her satırda aynı hizadan başlasın diye ad sütunu sabittir.
const NAME_WIDTH: f32 = 260.0;
const ROW_HEIGHT: f32 = 28.0;

const WINGET_STORE_PAGE: &str = "https://apps.microsoft.com/detail/9nblggh4nns1";

enum Message {
    /// Tarama sonuçları, hangi taramadan geldiğini de taşır; eski taramalar yok sayılır.
    Installed(u64, Result<HashSet<String>, String>),
    Upgrades(u64, Result<Upgrades, String>),
    Status(String, Status),
    QueueFinished,
}

/// Arka plandan arayüze mesaj yollar ve ekranı yeniler.
#[derive(Clone)]
struct Reporter {
    tx: Sender<Message>,
    ctx: egui::Context,
}

impl Reporter {
    fn send(&self, message: Message) {
        // Alıcı yalnızca pencere kapanırken yok olur, o durumda mesajın önemi kalmaz.
        if self.tx.send(message).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Install,
    Update,
}

enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
enum Filter {
    All,
    /// İşaretlenenler ve son kuyruktaki programlar.
    Selected,
    Category(String),
}

/// Son başlatılan kuyruk. Bittikten sonra da özet için saklanır.
struct Run {
    items: Vec<(String, String)>,
    cancel: Arc<AtomicBool>,
    active: bool,
}

pub struct KurulumcuApp {
    catalog: Catalog,
    winget: Option<Winget>,
    reporter: Reporter,
    rx: Receiver<Message>,

    installed: Load<HashSet<String>>,
    upgrades: Load<Upgrades>,
    scan_generation: u64,
    statuses: HashMap<String, Status>,
    run: Option<Run>,

    tab: Tab,
    filter: Filter,
    query: String,
    selected: HashSet<String>,
    selected_upgrades: HashSet<String>,
    /// Kullanıcının winget yerine resmi siteyi seçtiği programlar.
    prefer_direct: HashSet<String>,
    confirm_close: bool,
    close_anyway: bool,
}

impl KurulumcuApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, serde_json::Error> {
        crate::theme::install(&cc.egui_ctx);
        let (tx, rx) = channel();
        let mut app = Self {
            catalog: Catalog::embedded()?,
            winget: Winget::locate(),
            reporter: Reporter {
                tx,
                ctx: cc.egui_ctx.clone(),
            },
            rx,
            installed: Load::Loading,
            upgrades: Load::Loading,
            scan_generation: 0,
            statuses: HashMap::new(),
            run: None,
            tab: Tab::Install,
            filter: Filter::All,
            query: String::new(),
            selected: HashSet::new(),
            selected_upgrades: HashSet::new(),
            prefer_direct: HashSet::new(),
            confirm_close: false,
            close_anyway: false,
        };
        app.scan();
        Ok(app)
    }

    /// Kurulu programları ve bekleyen güncellemeleri yeniden okur.
    fn scan(&mut self) {
        let Some(winget) = self.winget.clone() else {
            self.installed = Load::Ready(HashSet::new());
            self.upgrades = Load::Failed("Güncelleme için winget gerekli".into());
            return;
        };
        self.upgrades = Load::Loading;
        self.scan_generation += 1;
        let generation = self.scan_generation;
        let reporter = self.reporter.clone();
        std::thread::spawn(move || {
            let installed = winget.installed().map_err(|e| e.to_string());
            reporter.send(Message::Installed(generation, installed));
            let upgrades = winget.upgrades().map_err(|e| e.to_string());
            reporter.send(Message::Upgrades(generation, upgrades));
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Installed(generation, _) | Message::Upgrades(generation, _)
                    if generation != self.scan_generation => {}
                Message::Installed(_, result) => {
                    self.installed = result.map_or_else(Load::Failed, Load::Ready);
                    let (catalog, installed) = (&self.catalog, &self.installed);
                    self.selected.retain(|id| {
                        !catalog
                            .apps
                            .iter()
                            .any(|a| a.id == *id && is_installed(installed, a))
                    });
                }
                Message::Upgrades(_, result) => {
                    if let Ok(Upgrades { list, .. }) = &result {
                        self.selected_upgrades
                            .retain(|id| list.iter().any(|u| u.id == *id));
                    }
                    self.upgrades = result.map_or_else(Load::Failed, Load::Ready);
                }
                Message::Status(key, status) => {
                    self.statuses.insert(key, status);
                }
                Message::QueueFinished => {
                    if let Some(run) = &mut self.run {
                        run.active = false;
                    }
                    self.confirm_close = false;
                    // Uzun kurulumlarda kullanıcı başka pencerededir; görev çubuğu haber verir.
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Informational,
                    ));
                    if self.close_anyway {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.scan();
                    }
                }
            }
        }
    }

    fn is_running(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.active)
    }

    fn method_for(&self, app: &App) -> Method {
        match &app.direct {
            Some(direct) if self.winget.is_none() || self.prefer_direct.contains(&app.id) => {
                Method::Direct(direct.clone())
            }
            _ => Method::Winget {
                id: app.winget.clone(),
                action: Action::Install,
            },
        }
    }

    fn start_install(&mut self) {
        let jobs = self
            .catalog
            .apps
            .iter()
            .filter(|app| self.selected.contains(&app.id))
            .map(|app| {
                let job = Job {
                    key: app.id.clone(),
                    method: self.method_for(app),
                };
                (job, app.name.clone())
            })
            .collect();
        self.selected.clear();
        self.start(jobs);
    }

    fn start_upgrade(&mut self) {
        let Load::Ready(upgrades) = &self.upgrades else {
            return;
        };
        let jobs = upgrades
            .list
            .iter()
            .filter(|u| self.selected_upgrades.contains(&u.id))
            .map(|u| {
                let job = Job {
                    key: upgrade_key(&u.id),
                    method: Method::Winget {
                        id: u.id.clone(),
                        action: Action::Upgrade,
                    },
                };
                (job, u.name.clone())
            })
            .collect();
        self.selected_upgrades.clear();
        self.start(jobs);
    }

    fn start(&mut self, jobs: Vec<(Job, String)>) {
        if jobs.is_empty() || self.is_running() {
            return;
        }
        self.statuses = jobs
            .iter()
            .map(|(job, _)| (job.key.clone(), Status::Waiting))
            .collect();
        let items = jobs
            .iter()
            .map(|(job, name)| (job.key.clone(), name.clone()))
            .collect();
        let jobs: Vec<Job> = jobs.into_iter().map(|(job, _)| job).collect();
        let cancel = Arc::new(AtomicBool::new(false));
        self.run = Some(Run {
            items,
            cancel: Arc::clone(&cancel),
            active: true,
        });
        let (reporter, winget) = (self.reporter.clone(), self.winget.clone());
        std::thread::spawn(move || {
            queue::run(
                &jobs,
                &cancel,
                |key, status| reporter.send(Message::Status(key.to_owned(), status)),
                |method, cancel, report| queue::execute(winget.as_ref(), method, cancel, report),
            );
            reporter.send(Message::QueueFinished);
        });
    }

    fn apply_profile(&mut self, index: usize) {
        let Some(profile) = self.catalog.profiles.get(index) else {
            return;
        };
        self.selected = self
            .catalog
            .apps
            .iter()
            .filter(|a| profile.apps.contains(&a.id) && self.can_install(a))
            .map(|a| a.id.clone())
            .collect();
    }

    fn can_install(&self, app: &App) -> bool {
        !is_installed(&self.installed, app) && (self.winget.is_some() || app.direct.is_some())
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            let updates = match &self.upgrades {
                Load::Ready(Upgrades { list, .. }) if !list.is_empty() => {
                    format!("Güncelle ({})", list.len())
                }
                _ => "Güncelle".to_owned(),
            };
            for (tab, label) in [(Tab::Install, "Kur".to_owned()), (Tab::Update, updates)] {
                let active = self.tab == tab;
                let text = RichText::new(label).font(semibold(20.0)).color(if active {
                    p.ink
                } else {
                    p.muted
                });
                let response = ui.add(egui::Button::selectable(false, text).frame(false));
                if active {
                    let r = response.rect;
                    ui.painter()
                        .hline(r.x_range(), r.bottom() + 3.0, Stroke::new(3.0, p.cobalt));
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        response.rect.expand(4.0),
                        4,
                        Stroke::new(1.5, p.link),
                        egui::StrokeKind::Outside,
                    );
                }
                if response.clicked() {
                    self.tab = tab;
                }
                ui.add_space(8.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.tab == Tab::Install {
                    self.search_box(ui);
                } else {
                    let idle = !matches!(self.upgrades, Load::Loading) && !self.is_running();
                    if ui
                        .add_enabled(idle, egui::Button::new("Yeniden denetle"))
                        .clicked()
                    {
                        self.scan();
                    }
                }
            });
        });
    }

    fn search_box(&mut self, ui: &mut egui::Ui) {
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Program ara (Ctrl+F)")
                .desired_width(240.0)
                .margin(egui::vec2(10.0, 7.0)),
        );
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            search.request_focus();
        }
        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.query.clear();
        }
        // Arama bütün programlara bakar; yoksa başka kategorideki program "yok" görünürdü.
        if search.changed() && !self.query.trim().is_empty() {
            self.filter = Filter::All;
        }
    }

    fn categories(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        let mut pick = |ui: &mut egui::Ui, filter: Filter, name: &str, count: usize| {
            let active = self.filter == filter;
            let (ink, muted) = if active {
                (egui::Color32::WHITE, egui::Color32::WHITE)
            } else {
                (p.ink, p.muted)
            };
            let response = ui.add(
                egui::Button::selectable(active, RichText::new(name).color(ink))
                    .right_text(RichText::new(count.to_string()).color(muted))
                    .min_size(egui::vec2(ui.available_width(), 32.0)),
            );
            if response.clicked() {
                self.filter = filter;
            }
        };
        let apps = &self.catalog.apps;
        let selected = apps
            .iter()
            .filter(|a| self.selected.contains(&a.id) || self.statuses.contains_key(&a.id))
            .count();
        pick(ui, Filter::All, "Tümü", apps.len());
        pick(ui, Filter::Selected, "Seçilenler", selected);
        ui.separator();
        for category in &self.catalog.categories {
            let count = apps.iter().filter(|a| a.category == category.id).count();
            let filter = Filter::Category(category.id.clone());
            pick(ui, filter, &category.name, count);
        }
    }

    fn is_listed(&self, app: &App, needle: &str) -> bool {
        let in_filter = match &self.filter {
            Filter::All => true,
            Filter::Selected => {
                self.selected.contains(&app.id) || self.statuses.contains_key(&app.id)
            }
            Filter::Category(id) => app.category == *id,
        };
        in_filter && app.matches(needle)
    }

    fn install_tab(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        if self.winget.is_none() {
            notice(ui, p, |ui| {
                ui.label(
                    "winget bu bilgisayarda yok. Şimdilik yalnızca resmi sitesi olan programlar kurulabilir.",
                );
                ui.hyperlink_to("winget'i Microsoft Store'dan kur", WINGET_STORE_PAGE);
            });
        }
        if let Load::Failed(error) = &self.installed {
            notice(ui, p, |ui| {
                ui.label(format!("Kurulu programlar okunamadı: {error}"));
            });
        }
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.set_row_height(32.0);
            ui.label(RichText::new("Hazır profil seç:").color(p.muted));
            for (index, profile) in self.catalog.profiles.iter().enumerate() {
                if ui.button(&profile.name).clicked() {
                    chosen = Some(index);
                }
            }
            if matches!(self.installed, Load::Loading) {
                ui.spinner();
                ui.label(RichText::new("Kurulu programlar denetleniyor").color(p.muted));
            }
        });
        if let Some(index) = chosen {
            self.apply_profile(index);
        }
        ui.add_space(4.0);

        let needle = fold(self.query.trim());
        let mut any = false;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for category in &self.catalog.categories {
                    let apps: Vec<&App> = self
                        .catalog
                        .apps
                        .iter()
                        .filter(|a| a.category == category.id && self.is_listed(a, &needle))
                        .collect();
                    if apps.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.add_space(10.0);
                    ui.label(RichText::new(&category.name).font(semibold(16.0)));
                    for app in apps {
                        let row = InstallRow {
                            app,
                            has_winget: self.winget.is_some(),
                            installed: is_installed(&self.installed, app),
                            enabled: self.can_install(app),
                            status: self.statuses.get(&app.id),
                        };
                        row.show(ui, &mut self.selected, &mut self.prefer_direct);
                    }
                }
                if !any {
                    ui.add_space(24.0);
                    ui.label(if needle.is_empty() {
                        "Henüz program seçmedin. Yukarıdan bir profil seç ya da Tümü'nden işaretle."
                            .to_owned()
                    } else {
                        format!(
                            "\"{}\" için sonuç yok. Başka bir ad dene ya da soldan Tümü'nü seç.",
                            self.query.trim()
                        )
                    });
                }
                ui.add_space(12.0);
            });
    }

    fn update_tab(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        let upgrades = match &self.upgrades {
            Load::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Güncellemeler denetleniyor");
                });
                return;
            }
            Load::Failed(error) => {
                notice(ui, p, |ui| {
                    ui.label(format!("Güncellemeler denetlenemedi: {error}"));
                });
                return;
            }
            Load::Ready(upgrades) => upgrades,
        };
        if upgrades.unreadable > 0 {
            notice(ui, p, |ui| {
                ui.label(format!(
                    "{} güncelleme okunamadı. Onlar için terminalde winget upgrade komutunu çalıştır.",
                    upgrades.unreadable
                ));
            });
        }
        let upgrades = &upgrades.list;
        if upgrades.is_empty() {
            ui.label("Güncellenecek program bulunamadı.");
            return;
        }
        let mut all = upgrades
            .iter()
            .all(|u| self.selected_upgrades.contains(&u.id));
        let toggled = ui
            .scope(|ui| {
                outline_checkbox(ui);
                ui.checkbox(&mut all, "Tümünü seç").changed()
            })
            .inner;
        if toggled {
            self.selected_upgrades = if all {
                upgrades.iter().map(|u| u.id.clone()).collect()
            } else {
                HashSet::new()
            };
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for upgrade in upgrades {
                    let status = self.statuses.get(&upgrade_key(&upgrade.id));
                    let clicked = row(ui, p, &upgrade.id, true, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(ROW_HEIGHT);
                            checkbox(ui, &mut self.selected_upgrades, &upgrade.id, &upgrade.name);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} → {}",
                                        upgrade.current, upgrade.available
                                    ))
                                    .color(p.muted),
                                );
                                status_label(ui, p, status);
                            });
                        });
                        error_line(ui, p, status);
                    });
                    if clicked {
                        toggle(&mut self.selected_upgrades, &upgrade.id);
                    }
                }
            });
    }

    fn has_failures(&self) -> bool {
        let prefix = upgrade_key("");
        self.statuses.iter().any(|(key, status)| {
            matches!(status, Status::Failed(_))
                && key.starts_with(&prefix) == (self.tab == Tab::Update)
        })
    }

    fn reselect_failed(&mut self) {
        let prefix = upgrade_key("");
        for (key, status) in &self.statuses {
            if !matches!(status, Status::Failed(_)) {
                continue;
            }
            match (self.tab, key.strip_prefix(&prefix)) {
                (Tab::Update, Some(id)) => self.selected_upgrades.insert(id.to_owned()),
                (Tab::Install, None) => self.selected.insert(key.clone()),
                _ => false,
            };
        }
    }

    /// Alt şerit: seçim sayısı ve ana düğme ya da her programın bir parça olduğu ilerleme çubuğu.
    fn footer(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        if let Some(run) = &self.run {
            run_bar(ui, p, run, &self.statuses);
        }
        let running = self.is_running();
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            let count = match self.tab {
                Tab::Install => self.selected.len(),
                Tab::Update => self.selected_upgrades.len(),
            };
            let summary = match &self.run {
                Some(run) if running || count == 0 => run_summary(run, &self.statuses),
                _ if count == 0 => match self.tab {
                    Tab::Install => "Kurmak istediğin programları işaretle.".into(),
                    Tab::Update => "Güncellemek istediğin programları işaretle.".into(),
                },
                _ => format!("{count} program seçildi"),
            };
            ui.label(summary);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if running {
                    let stopping = self
                        .run
                        .as_ref()
                        .is_some_and(|r| r.cancel.load(Ordering::Relaxed));
                    let label = if stopping { "Durduruluyor" } else { "Durdur" };
                    let button = ui
                        .add_enabled(!stopping, egui::Button::new(label))
                        .on_hover_text("Süren kurulum tamamlanır, kalanlar atlanır");
                    if let (true, Some(run)) = (button.clicked(), &self.run) {
                        run.cancel.store(true, Ordering::Relaxed);
                    }
                    return;
                }
                let verb = match (self.tab, count) {
                    (Tab::Install, 0) => "Seçilenleri kur".to_owned(),
                    (Tab::Update, 0) => "Seçilenleri güncelle".to_owned(),
                    (Tab::Install, n) => format!("{n} programı kur"),
                    (Tab::Update, n) => format!("{n} programı güncelle"),
                };
                let text = RichText::new(verb).font(semibold(15.0));
                let button = if count > 0 {
                    egui::Button::new(text.color(egui::Color32::WHITE)).fill(p.cobalt)
                } else {
                    egui::Button::new(text)
                };
                if ui
                    .add_enabled(count > 0, button.min_size(egui::vec2(170.0, 38.0)))
                    .clicked()
                {
                    match self.tab {
                        Tab::Install => self.start_install(),
                        Tab::Update => self.start_upgrade(),
                    }
                }
                if count == 0
                    && self.has_failures()
                    && ui.button("Hatalıları yeniden seç").clicked()
                {
                    self.reselect_failed();
                }
                if count > 0 && ui.button("Seçimi temizle").clicked() {
                    match self.tab {
                        Tab::Install => self.selected.clear(),
                        Tab::Update => self.selected_upgrades.clear(),
                    }
                }
            });
        });
    }

    /// Kurulum sürerken pencere yanlışlıkla kapatılırsa sorar.
    fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.is_running() && !self.close_anyway
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // Pencere küçültülmüşken görev çubuğundan kapatıldıysa soru görünsün.
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.confirm_close = true;
        }
    }

    fn close_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_close {
            return;
        }
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20);
        let modal = egui::Modal::new(egui::Id::unique("confirm-close")).frame(frame);
        modal.show(ctx, |ui| {
            ui.set_max_width(380.0);
            if self.close_anyway {
                ui.label("İndirme durduruluyor, pencere birazdan kapanacak.");
                return;
            }
            ui.heading("Kurulum sürüyor");
            ui.label(
                "Şimdi kapatırsan süren kurulum arka planda bitebilir, kalan programlar kurulmaz.",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Kuruluma devam et").clicked() {
                    self.confirm_close = false;
                }
                if ui.button("Yine de kapat").clicked() {
                    self.close_anyway = true;
                    if let Some(run) = &self.run {
                        run.cancel.store(true, Ordering::Relaxed);
                    }
                    // İndirme hemen kesilir; yarım dosya silinsin diye kuyruğun bitmesi beklenir.
                    let downloading = self
                        .statuses
                        .values()
                        .any(|s| matches!(s, Status::Downloading { .. }));
                    if !downloading {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            });
        });
    }
}

impl eframe::App for KurulumcuApp {
    /// Pencere gizliyken de çalışır, `ui` çalışmaz.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        self.guard_close(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.close_dialog(&ctx);

        let p = palette(ui);
        let bar = egui::Frame::new()
            .fill(p.surface)
            .inner_margin(egui::Margin::symmetric(20, 14));
        egui::Panel::top("header")
            .frame(bar)
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("footer")
            .frame(bar)
            .show(ui, |ui| self.footer(ui));
        if self.tab == Tab::Install {
            egui::Panel::left("categories")
                .resizable(false)
                .exact_size(210.0)
                .frame(egui::Frame::new().fill(p.ground).inner_margin(12))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.categories(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.ground)
                    .inner_margin(egui::Margin::symmetric(20, 14)),
            )
            .show(ui, |ui| match self.tab {
                Tab::Install => self.install_tab(ui),
                Tab::Update => self.update_tab(ui),
            });
    }
}

struct InstallRow<'a> {
    app: &'a App,
    has_winget: bool,
    installed: bool,
    enabled: bool,
    status: Option<&'a Status>,
}

impl InstallRow<'_> {
    fn show(
        self,
        ui: &mut egui::Ui,
        selected: &mut HashSet<String>,
        prefer_direct: &mut HashSet<String>,
    ) {
        let p = palette(ui);
        let app = self.app;
        let clicked = row(ui, p, &app.id, self.enabled, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(ROW_HEIGHT);
                let name_column = egui::vec2(NAME_WIDTH, ROW_HEIGHT);
                ui.allocate_ui_with_layout(
                    name_column,
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(NAME_WIDTH);
                        if self.installed {
                            installed_name(ui, p, &app.name);
                        } else {
                            ui.add_enabled_ui(self.enabled, |ui| {
                                checkbox(ui, selected, &app.id, &app.name);
                            });
                        }
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.hyperlink_to("Site", &app.homepage)
                        .on_hover_text(&app.homepage);
                    if !self.installed {
                        self.source_picker(ui, prefer_direct);
                    }
                    match self.status {
                        Some(_) => status_label(ui, p, self.status),
                        None if self.installed => {
                            ui.label(RichText::new("Kurulu").color(p.turquoise));
                        }
                        None => {}
                    }
                    // Kalan genişliği açıklama alır, sığmazsa kısalır.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&app.description).color(p.muted))
                                .truncate(),
                        );
                    });
                });
            });
            error_line(ui, p, self.status);
        });
        if clicked {
            toggle(selected, &app.id);
        }
    }

    fn source_picker(&self, ui: &mut egui::Ui, prefer_direct: &mut HashSet<String>) {
        let app = self.app;
        let Some(direct) = &app.direct else {
            ui.label(RichText::new("winget").small().color(palette(ui).muted));
            return;
        };
        let mut use_direct = !self.has_winget || prefer_direct.contains(&app.id);
        let before = use_direct;
        let hint = if direct.is_silent() {
            "Üreticinin sitesinden indirir, dijital imzasını denetler ve sessizce kurar"
        } else {
            "Üreticinin sitesinden indirir ve imzasını denetler. Kurulum penceresinde sen ilerlersin"
        };
        ui.scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            // Sağdan sola düzende ilk eklenen en sağda durur.
            ui.selectable_value(&mut use_direct, true, RichText::new("resmi site").small())
                .on_hover_text(hint);
            ui.add_enabled_ui(self.has_winget, |ui| {
                ui.selectable_value(&mut use_direct, false, RichText::new("winget").small());
            });
        });
        if use_direct != before {
            if use_direct {
                prefer_direct.insert(app.id.clone());
            } else {
                prefer_direct.remove(&app.id);
            }
        }
    }
}

fn upgrade_key(id: &str) -> String {
    format!("upgrade:{id}")
}

fn is_installed(installed: &Load<HashSet<String>>, app: &App) -> bool {
    matches!(installed, Load::Ready(ids) if ids.iter().any(|id| app.is_known_as(id)))
}

fn checkbox(ui: &mut egui::Ui, selected: &mut HashSet<String>, id: &str, name: &str) {
    let mut on = selected.contains(id);
    let response = ui
        .scope(|ui| {
            outline_checkbox(ui);
            ui.checkbox(&mut on, RichText::new(name).font(semibold(14.5)))
        })
        .inner;
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if response.changed() {
        toggle(selected, id);
    }
}

fn toggle(selected: &mut HashSet<String>, id: &str) {
    if !selected.remove(id) {
        selected.insert(id.to_owned());
    }
}

/// Kurulu programda işaretlenecek bir şey yoktur: kutu yerine onay işareti, soluk değil okunur ad.
fn installed_name(ui: &mut egui::Ui, p: Palette, name: &str) {
    let size = egui::Vec2::splat(ui.spacing().icon_width);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let at = |x: f32, y: f32| rect.min + egui::vec2(x, y) * rect.size();
    let stroke = Stroke::new(2.0, p.turquoise);
    ui.painter()
        .line_segment([at(0.18, 0.52), at(0.42, 0.76)], stroke);
    ui.painter()
        .line_segment([at(0.42, 0.76), at(0.84, 0.26)], stroke);
    ui.add_space(ui.spacing().icon_spacing - ui.spacing().item_spacing.x);
    ui.label(RichText::new(name).font(semibold(14.5)).color(p.muted));
}

/// Kutunun kenarı satır zemininden ayırt edilebilsin diye çizgi renginden koyudur.
fn outline_checkbox(ui: &mut egui::Ui) {
    let muted = palette(ui).muted;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, muted);
}

/// Bütün yüzeyi tıklanabilen satır. İçindeki düğme ve bağlantılar kendi tıklamalarını alır.
/// Klavye odağı satırda değil, içindeki onay kutusundadır.
fn row(
    ui: &mut egui::Ui,
    p: Palette,
    id: &str,
    clickable: bool,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let sense = if clickable {
        Sense::CLICK
    } else {
        Sense::hover()
    };
    let builder = egui::UiBuilder::new().id_salt(id).sense(sense);
    let response = ui
        .scope_builder(builder, |ui| {
            let hovered = clickable && ui.response().contains_pointer();
            egui::Frame::new()
                .fill(if hovered { p.hover } else { p.surface })
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(12, 4))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    content(ui);
                });
        })
        .response;
    clickable && response.clicked()
}

fn notice(ui: &mut egui::Ui, p: Palette, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.coral))
        .corner_radius(4)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.horizontal_wrapped(content);
        });
    ui.add_space(6.0);
}

fn status_label(ui: &mut egui::Ui, p: Palette, status: Option<&Status>) {
    let Some(status) = status else { return };
    let (text, color) = match status {
        Status::Waiting => ("Sırada".to_owned(), p.muted),
        Status::Working => ("Kuruluyor".to_owned(), p.link),
        Status::Downloading { done, total } => (download_text(*done, *total), p.link),
        Status::Installed => ("Tamamlandı".to_owned(), p.turquoise),
        Status::AlreadyCurrent => ("Zaten güncel".to_owned(), p.turquoise),
        Status::RebootNeeded => ("Yeniden başlatınca tamamlanır".to_owned(), p.turquoise),
        Status::Skipped => ("Atlandı".to_owned(), p.muted),
        Status::Failed(_) => ("Kurulamadı".to_owned(), p.coral),
    };
    ui.label(RichText::new(text).color(color));
}

fn error_line(ui: &mut egui::Ui, p: Palette, status: Option<&Status>) {
    if let Some(Status::Failed(reason)) = status {
        ui.add(egui::Label::new(RichText::new(reason).color(p.coral)).selectable(true));
    }
}

fn download_text(done: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 => format!("İndiriliyor, %{}", done * 100 / total),
        _ => format!("İndiriliyor, {} MB", done / 1_000_000),
    }
}

fn run_bar(ui: &mut egui::Ui, p: Palette, run: &Run, statuses: &HashMap<String, Status>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::hover());
    let count = run.items.len() as f32;
    let gap = if run.items.len() > 60 { 1.0 } else { 3.0 };
    let width = (rect.width() - gap * (count - 1.0)) / count;
    for (index, (key, name)) in run.items.iter().enumerate() {
        let left = rect.left() + index as f32 * (width + gap);
        let cell = egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(width, rect.height()),
        );
        ui.painter().rect_filled(cell, 2, p.line);
        let (fraction, color) = match statuses.get(key) {
            None | Some(Status::Waiting | Status::Skipped) => (0.0, p.line),
            Some(Status::Working) => (1.0, p.link),
            Some(Status::Downloading { done, total }) => {
                // Boyut bilinmiyorsa çubuk dolu görünüp yanıltmasın.
                let fraction = total.map_or(0.05, |t| *done as f32 / t.max(1) as f32);
                (fraction.clamp(0.05, 1.0), p.link)
            }
            Some(Status::Installed | Status::AlreadyCurrent | Status::RebootNeeded) => {
                (1.0, p.turquoise)
            }
            Some(Status::Failed(_)) => (1.0, p.coral),
        };
        let fill =
            egui::Rect::from_min_size(cell.min, egui::vec2(cell.width() * fraction, cell.height()));
        ui.painter().rect_filled(fill, 2, color);
        ui.interact(cell, ui.scope_id().with(("run", index)), Sense::hover())
            .on_hover_text(name);
    }
    ui.add_space(6.0);
}

fn run_summary(run: &Run, statuses: &HashMap<String, Status>) -> String {
    let status = |key: &String| statuses.get(key);
    let total = run.items.len();
    if run.active {
        let done = run
            .items
            .iter()
            .filter(|(k, _)| status(k).is_some_and(Status::is_finished))
            .count();
        let current = run
            .items
            .iter()
            .find(|(k, _)| {
                matches!(
                    status(k),
                    Some(Status::Working | Status::Downloading { .. })
                )
            })
            .map_or("Hazırlanıyor", |(_, name)| name);
        return format!("{current} ({done}/{total} tamamlandı)");
    }
    let count = |test: fn(&Status) -> bool| {
        run.items
            .iter()
            .filter(|(k, _)| status(k).is_some_and(test))
            .count()
    };
    let failed = count(|s| matches!(s, Status::Failed(_)));
    let skipped = count(|s| matches!(s, Status::Skipped));
    let reboot = count(|s| matches!(s, Status::RebootNeeded));
    let mut text = format!("{} program tamam", total - failed - skipped);
    if failed > 0 {
        text += &format!(", {failed} hata");
    }
    if skipped > 0 {
        text += &format!(", {skipped} atlandı");
    }
    if reboot > 0 {
        text += ". Bilgisayarı yeniden başlat";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Satırı gerçek fare olaylarıyla tıklar; seçilenleri ve resmi site tercihlerini döndürür.
    fn click_row(at: egui::Pos2, installed: bool) -> (HashSet<String>, HashSet<String>) {
        let catalog = Catalog::embedded().expect("katalog okunmalı");
        let app = catalog
            .apps
            .iter()
            .find(|app| app.direct.is_some())
            .expect("resmi site kaynağı olan bir program olmalı");
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let (mut selected, mut direct) = (HashSet::new(), HashSet::new());
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = egui::Event::PointerMoved(at);
        for events in [vec![], vec![moved], vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 200.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                InstallRow {
                    app,
                    installed,
                    has_winget: true,
                    enabled: !installed,
                    status: None,
                }
                .show(ui, &mut selected, &mut direct);
            });
            output.textures_delta.clear();
        }
        (selected, direct)
    }

    #[test]
    fn a_click_anywhere_on_the_row_selects_once() {
        for x in [20.0, 60.0, 350.0] {
            let (selected, _) = click_row(egui::pos2(x, 18.0), false);
            assert_eq!(selected.len(), 1, "x = {x}");
        }
    }

    #[test]
    fn source_buttons_do_not_toggle_the_row() {
        let hit = (600..790_u16).step_by(5).find_map(|x| {
            let (selected, direct) = click_row(egui::pos2(f32::from(x), 18.0), false);
            (!direct.is_empty()).then_some(selected)
        });
        assert_eq!(hit, Some(HashSet::new()));
    }

    #[test]
    fn installed_rows_cannot_be_selected() {
        for x in [20.0, 60.0, 350.0] {
            assert!(click_row(egui::pos2(x, 18.0), true).0.is_empty(), "x = {x}");
        }
    }

    #[test]
    fn summary_counts_every_outcome() {
        let keys = ["a", "b", "c", "d"];
        let run = Run {
            items: keys.map(|k| (k.to_owned(), k.to_owned())).to_vec(),
            cancel: Arc::default(),
            active: false,
        };
        let statuses = HashMap::from([
            ("a".to_owned(), Status::Installed),
            ("b".to_owned(), Status::Failed("x".into())),
            ("c".to_owned(), Status::Skipped),
            ("d".to_owned(), Status::RebootNeeded),
        ]);
        assert_eq!(
            run_summary(&run, &statuses),
            "2 program tamam, 1 hata, 1 atlandı. Bilgisayarı yeniden başlat"
        );
    }

    #[test]
    fn download_text_handles_unknown_size() {
        assert_eq!(download_text(50, Some(200)), "İndiriliyor, %25");
        assert_eq!(download_text(3_000_000, None), "İndiriliyor, 3 MB");
        assert_eq!(download_text(0, Some(0)), "İndiriliyor, 0 MB");
    }
}
