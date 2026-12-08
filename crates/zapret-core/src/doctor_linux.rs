//! Linux Doctor rules. The daemon gathers operating-system facts separately.
use crate::{DoctorCheck, ErrorCode, doctor::Facts};

pub struct FactsLinux {
    pub service: Facts,
    /// The packet filter works: nftables, or iptables where `iptables`.
    pub nft_available: bool,
    /// The system has iptables instead of nftables (Keenetic).
    pub iptables: bool,
    pub queue_available: bool,
    pub queue_busy: bool,
    pub table_present: bool,
    pub conflicts: Vec<String>,
}

pub fn checks(f: &FactsLinux) -> Vec<DoctorCheck> {
    // `code` names the failure; a passed check carries none.
    let check = |name: &str, ok: bool, code: ErrorCode, detail: String| DoctorCheck {
        name: name.into(),
        ok,
        detail: Some(detail),
        code: (!ok).then_some(code),
    };
    let text = |ok, yes: &str, no: &str| if ok { yes.to_owned() } else { no.to_owned() };
    let mut checks = vec![
        check(
            "Системная служба",
            true,
            ErrorCode::SvcDown,
            "Служба отвечает".into(),
        ),
        check(
            "Движок",
            !f.service.enabled || f.service.engine_running,
            ErrorCode::EngineDown,
            if f.service.engine_running {
                "nfqws запущен".into()
            } else if f.service.enabled {
                format!(
                    "Обход включён, но nfqws остановлен. {}",
                    f.service.engine_warnings.join(" ")
                )
            } else {
                "Обход выключен".into()
            },
        ),
        check(
            "Файлы движка",
            f.service.engine_files,
            ErrorCode::EngineFiles,
            text(
                f.service.engine_files,
                "nfqws и каталог стратегий на месте",
                "Не хватает nfqws или strategies.json. Переустановите архив Iolit.",
            ),
        ),
        if f.iptables {
            check(
                "iptables",
                f.nft_available,
                ErrorCode::NftMissing,
                text(
                    f.nft_available,
                    "iptables доступен, nftables в системе нет",
                    "Не удалось прочитать таблицу mangle iptables.",
                ),
            )
        } else {
            check(
                "nftables",
                f.nft_available,
                ErrorCode::NftMissing,
                text(
                    f.nft_available,
                    "nft доступен",
                    "Не удалось прочитать таблицы nftables. Проверьте установку nft и права службы.",
                ),
            )
        },
        check(
            "Очередь ядра",
            f.queue_available,
            ErrorCode::QueueMissing,
            text(
                f.queue_available,
                "nfnetlink_queue доступен",
                "nfnetlink_queue недоступен. Выполните sudo modprobe nfnetlink_queue.",
            ),
        ),
        check(
            "Очередь 200",
            f.queue_available && f.queue_busy == f.service.engine_running,
            if f.queue_available {
                ErrorCode::QueueBusy
            } else {
                ErrorCode::QueueMissing
            },
            if !f.queue_available {
                "Не удалось прочитать очереди ядра".into()
            } else if f.service.engine_running && f.queue_busy {
                "Очередь обслуживается движком".into()
            } else if f.queue_busy {
                "Очередь занята при остановленном движке Iolit. Остановите другой nfqws.".into()
            } else if f.service.engine_running {
                "nfqws запущен, но очередь 200 не найдена".into()
            } else {
                "Очередь свободна".into()
            },
        ),
        check(
            if f.iptables {
                "Цепочки IOLIT в iptables"
            } else {
                "Таблица inet iolit"
            },
            f.nft_available && f.table_present == f.service.engine_running,
            if f.nft_available {
                ErrorCode::NftTable
            } else {
                ErrorCode::NftMissing
            },
            if !f.nft_available {
                "Не удалось прочитать таблицы nftables".into()
            } else if f.iptables {
                if f.table_present && f.service.engine_running {
                    "Цепочки на месте".into()
                } else if f.table_present {
                    "Цепочки есть при выключенном обходе. Проверьте другую установку обхода.".into()
                } else if f.service.engine_running {
                    "Цепочек обхода нет. Служба вернёт их в течение 5 секунд.".into()
                } else {
                    "Обход выключен, цепочек нет".into()
                }
            } else if f.table_present && f.service.engine_running {
                "Таблица присутствует".into()
            } else if f.table_present {
                "Таблица присутствует при выключенном обходе. Проверьте другую установку обхода."
                    .into()
            } else if f.service.engine_running {
                "Таблица обхода отсутствует".into()
            } else {
                "Обход выключен, таблица отсутствует".into()
            },
        ),
        check(
            "Другие программы обхода",
            f.conflicts.is_empty(),
            ErrorCode::BypassConflict,
            if f.conflicts.is_empty() {
                "Не найдены".into()
            } else {
                format!(
                    "Работает: {}. Остановите лишние программы обхода.",
                    f.conflicts.join(", ")
                )
            },
        ),
        crate::doctor::vpn(&f.service),
    ];
    if let Some(ok) = f.service.dns {
        checks.push(check("DNS", ok, ErrorCode::DnsBlocked,
            text(ok, "Системный DNS находит адрес YouTube", "Системный DNS не находит адрес YouTube. Проверьте DNS в настройках подключения или systemd-resolved.")));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_kernel_state_does_not_report_a_free_queue_or_missing_table() {
        let facts = FactsLinux {
            service: Facts::default(),
            nft_available: false,
            iptables: false,
            queue_available: false,
            queue_busy: false,
            table_present: false,
            conflicts: vec![],
        };
        let result = checks(&facts);
        for (name, code) in [
            ("Очередь 200", ErrorCode::QueueMissing),
            ("Таблица inet iolit", ErrorCode::NftMissing),
        ] {
            let check = result.iter().find(|c| c.name == name).unwrap();
            assert!(!check.ok);
            assert_eq!(check.code, Some(code));
            assert!(
                check
                    .detail
                    .as_ref()
                    .unwrap()
                    .contains("Не удалось прочитать")
            );
        }
    }

    #[test]
    fn linux_checks_distinguish_disabled_service_from_queue_conflicts() {
        let mut facts = FactsLinux {
            service: Facts {
                engine_files: true,
                ..Default::default()
            },
            nft_available: true,
            iptables: false,
            queue_available: true,
            queue_busy: false,
            table_present: false,
            conflicts: vec![],
        };
        assert!(checks(&facts).iter().all(|c| c.ok));
        facts.queue_busy = true;
        assert!(
            !checks(&facts)
                .iter()
                .find(|c| c.name == "Очередь 200")
                .unwrap()
                .ok
        );
        facts.service.enabled = true;
        facts.service.engine_running = true;
        facts.table_present = true;
        assert!(checks(&facts).iter().all(|c| c.ok));
        facts.conflicts.push("nfqws (другой процесс)".into());
        assert!(
            !checks(&facts)
                .iter()
                .find(|c| c.name == "Другие программы обхода")
                .unwrap()
                .ok
        );
    }
}
