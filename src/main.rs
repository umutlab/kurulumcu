#![windows_subsystem = "windows"]

use eframe::egui;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};

fn main() -> eframe::Result {
    // Exe çoğunlukla İndirilenler klasöründen açılır. Oraya bırakılmış sahte bir DLL'in
    // çalışırken yüklenmesini önler; bağlama sırasındaki DLL'leri .cargo/config.toml korur.
    // SAFETY: Yalnızca bu sürecin arama yolunu değiştirir, işaretçi almaz.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(eframe::Error::AppCreation(
            std::io::Error::last_os_error().into(),
        ));
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1000.0, 700.0])
        .with_min_inner_size([760.0, 480.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/kurulumcu.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Kurulumcu",
        options,
        Box::new(|cc| Ok(Box::new(kurulumcu::ui::KurulumcuApp::new(cc)?))),
    )
}
