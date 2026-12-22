//! Katalogdaki resmi site kaynaklarını indirir ve imzalarını doğrular. Hiçbirini çalıştırmaz.
//!
//! `cargo run --release --example dogrula [-- program-kimliği ...]`

use kurulumcu::{catalog::Catalog, direct};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn main() -> ExitCode {
    let only: Vec<String> = std::env::args().skip(1).collect();
    let catalog = Catalog::embedded().expect("katalog testle doğrulanır");
    let sources: Vec<_> = catalog
        .apps
        .iter()
        .filter(|a| only.is_empty() || only.contains(&a.id))
        .filter_map(|a| a.direct.as_ref().map(|d| (&a.id, d)))
        .collect();
    let (next, failures) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some((id, source)) = sources.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match direct::fetch(source, &cancel, |_, _| {}) {
                        Ok(_) => println!("tamam  {id}"),
                        Err(error) => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            println!("HATA   {id}: {error}");
                        }
                    }
                }
            });
        }
    });
    let failed = failures.into_inner();
    println!("{} kaynak, {failed} hata", sources.len());
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
