//! macOS Doctor rules. The daemon gathers operating-system facts separately.
use crate::{DoctorCheck, ErrorCode, doctor::Facts};

pub struct FactsMac {
    pub service: Facts,
    /// The network the engine works on: interface and router, or why there
    /// is none.
    pub uplink: Result<String, String>,
    /// Whether the bypass rules are in pf; `None`: pf could not be read.
    pub rules_present: Option<bool>,
    pub conflicts: Vec<String>,
}

pub fn checks(f: &FactsMac) -> Vec<DoctorCheck> {
    // `code` names the failure; a passed check carries none.
    let check = |name: &str, ok: bool, code: ErrorCode, detail: String| DoctorCheck {
        name: name.into(),
        ok,
        detail: Some(detail),
        code: (!ok).then_some(code),
    };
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
                "nfqws2 запущен".into()
            } else if f.service.enabled {
                format!(
                    "Обход включён, но nfqws2 остановлен. {}",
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
            if f.service.engine_files {
                "nfqws2 и каталог стратегий на месте".into()
            } else {
                "Не хватает nfqws2 или strategies.json. Установите службу заново из Iolit.app."
                    .into()
            },
        ),
        match &f.uplink {
            Ok(network) => check("Сеть", true, ErrorCode::NetUplink, network.clone()),
            Err(e) => check(
                "Сеть",
                // Without the bypass nothing needs the router.
                !f.service.enabled,
                ErrorCode::NetUplink,
                format!("{e}. Обход работает через роутер с адресом IPv4."),
            ),
        },
        check(
            "Правила pf",
            f.rules_present == Some(f.service.engine_running),
            ErrorCode::PfRules,
            match (f.rules_present, f.service.engine_running) {
                (None, _) => "Не удалось прочитать правила pf".into(),
                (Some(true), true) => "Правила обхода на месте".into(),
                (Some(true), false) => {
                    "Правила обхода остались при выключенном обходе. Выключите и включите обход."
                        .into()
                }
                (Some(false), true) => "nfqws2 запущен, но правил обхода в pf нет".into(),
                (Some(false), false) => "Обход выключен, правил нет".into(),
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
        checks.push(check(
            "DNS",
            ok,
            ErrorCode::DnsBlocked,
            if ok {
                "Системный DNS находит адрес YouTube".into()
            } else {
                "Системный DNS не находит адрес YouTube. Проверьте DNS в настройках сети macOS."
                    .into()
            },
        ));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> FactsMac {
        FactsMac {
            service: Facts {
                engine_files: true,
                ..Default::default()
            },
            uplink: Ok("Wi-Fi en0, роутер 192.168.0.1".into()),
            rules_present: Some(false),
            conflicts: vec![],
        }
    }

    #[test]
    fn a_healthy_mac_passes_on_and_off() {
        let mut f = facts();
        assert!(checks(&f).iter().all(|c| c.ok));
        f.service.enabled = true;
        f.service.engine_running = true;
        f.rules_present = Some(true);
        assert!(checks(&f).iter().all(|c| c.ok));
    }

    #[test]
    fn missing_rules_router_and_conflicts_are_reported() {
        let code =
            |f: &FactsMac, name: &str| checks(f).into_iter().find(|c| c.name == name).unwrap().code;
        let mut f = facts();
        f.service.enabled = true;
        f.service.engine_running = true;
        assert_eq!(code(&f, "Правила pf"), Some(ErrorCode::PfRules));
        f.rules_present = None;
        assert_eq!(code(&f, "Правила pf"), Some(ErrorCode::PfRules));
        f.uplink = Err("Нет шлюза по умолчанию".into());
        assert_eq!(code(&f, "Сеть"), Some(ErrorCode::NetUplink));
        f.service.enabled = false;
        assert_eq!(code(&f, "Сеть"), None);
        f.conflicts.push("ciadpi (PID 42)".into());
        assert_eq!(
            code(&f, "Другие программы обхода"),
            Some(ErrorCode::BypassConflict)
        );
    }
}
