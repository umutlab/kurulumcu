//! Sıralı iş kuyruğu. Windows Installer aynı anda tek kuruluma izin verir, bu yüzden paralel değildir.

use crate::catalog::DirectSource;
use crate::winget::{self, Winget};
use crate::{direct, winget::Action};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone)]
pub struct Job {
    /// Arayüzün sonucu eşleştirdiği anahtar.
    pub key: String,
    pub method: Method,
}

#[derive(Debug, Clone)]
pub enum Method {
    Winget { id: String, action: Action },
    Direct(DirectSource),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Waiting,
    Working,
    Downloading { done: u64, total: Option<u64> },
    Installed,
    AlreadyCurrent,
    RebootNeeded,
    Skipped,
    Failed(String),
}

impl Status {
    pub fn is_finished(&self) -> bool {
        !matches!(
            self,
            Self::Waiting | Self::Working | Self::Downloading { .. }
        )
    }
}

/// İşleri sırayla çalıştırır. Bir işin hatası sonrakileri durdurmaz.
/// `cancel` ayarlanırsa çalışan kurulum tamamlanır, kalanlar atlanır.
pub fn run(
    jobs: &[Job],
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, Status),
    mut execute: impl FnMut(&Method, &AtomicBool, &mut dyn FnMut(Status)) -> Status,
) {
    for job in jobs {
        let status = if cancel.load(Ordering::Relaxed) {
            Status::Skipped
        } else {
            report(&job.key, Status::Working);
            execute(&job.method, cancel, &mut |s| report(&job.key, s))
        };
        report(&job.key, status);
    }
}

pub fn execute(
    winget: Option<&Winget>,
    method: &Method,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(Status),
) -> Status {
    match method {
        Method::Winget { id, action } => {
            let Some(winget) = winget else {
                return Status::Failed("winget bu bilgisayarda yok".into());
            };
            match winget.run(*action, id) {
                Ok(winget::Success::Done) => Status::Installed,
                Ok(winget::Success::AlreadyCurrent) => Status::AlreadyCurrent,
                Ok(winget::Success::RebootNeeded) => Status::RebootNeeded,
                Err(error) => Status::Failed(error.to_string()),
            }
        }
        Method::Direct(source) => {
            let mut last_percent = None;
            let result = direct::install(source, cancel, |done, total| {
                // Arayüzü her 128 KB'de değil, yüzde değiştikçe uyar.
                let step = total.map_or(done / 1_000_000, |t| done * 100 / t.max(1));
                if last_percent != Some(step) {
                    last_percent = Some(step);
                    report(if total == Some(done) {
                        Status::Working
                    } else {
                        Status::Downloading { done, total }
                    });
                }
            });
            match result {
                Ok(direct::Success::Done) => Status::Installed,
                Ok(direct::Success::AlreadyCurrent) => Status::AlreadyCurrent,
                Ok(direct::Success::RebootNeeded) => Status::RebootNeeded,
                Err(direct::Error::Cancelled) => Status::Skipped,
                Err(error) => Status::Failed(error.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jobs() -> Vec<Job> {
        ["a", "b", "c"]
            .map(|key| Job {
                key: key.into(),
                method: Method::Winget {
                    id: format!("Test.{key}"),
                    action: Action::Install,
                },
            })
            .to_vec()
    }

    fn finals(log: &[(String, Status)]) -> Vec<Status> {
        log.iter()
            .filter(|(_, s)| s.is_finished())
            .map(|(_, s)| s.clone())
            .collect()
    }

    #[test]
    fn failure_does_not_stop_the_queue() {
        let mut log = Vec::new();
        let mut n = 0;
        run(
            &jobs(),
            &AtomicBool::new(false),
            |k, s| log.push((k.to_owned(), s)),
            |_, _, _| {
                n += 1;
                if n == 1 {
                    Status::Failed("x".into())
                } else {
                    Status::Installed
                }
            },
        );
        assert_eq!(
            finals(&log),
            [
                Status::Failed("x".into()),
                Status::Installed,
                Status::Installed
            ]
        );
    }

    #[test]
    fn cancel_finishes_current_and_skips_rest() {
        let mut log = Vec::new();
        run(
            &jobs(),
            &AtomicBool::new(false),
            |k, s| log.push((k.to_owned(), s)),
            |_, cancel, _| {
                cancel.store(true, Ordering::Relaxed);
                Status::Installed
            },
        );
        assert_eq!(
            finals(&log),
            [Status::Installed, Status::Skipped, Status::Skipped]
        );
    }

    #[test]
    fn missing_winget_is_reported() {
        let job = &jobs()[0];
        let status = execute(None, &job.method, &AtomicBool::new(false), &mut |_| {});
        assert!(matches!(status, Status::Failed(_)));
    }
}
