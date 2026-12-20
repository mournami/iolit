//! What each error code means and what to do, available offline in the
//! terminal. The long form is `docs/ERRORS.ru.md`.
use zapret_core::ErrorCode;

pub struct Explanation {
    pub title: &'static str,
    pub meaning: &'static str,
    pub action: &'static str,
}

pub fn parse(text: &str) -> Option<ErrorCode> {
    let wanted = text.trim_matches(['[', ']']);
    ErrorCode::ALL
        .into_iter()
        .find(|code| code.as_str().eq_ignore_ascii_case(wanted))
}

pub fn explain(code: ErrorCode) -> Explanation {
    let (title, meaning, action) = match code {
        ErrorCode::SvcDown => (
            "Служба не отвечает",
            "Программа не может связаться со службой Iolit: она не установлена, не запущена \
             или ваш пользователь не в группе iolit.",
            "Перезагрузите компьютер. Если не помогло, установите последнюю версию заново \
             (на Linux запустите install.sh) и перелогиньтесь.",
        ),
        ErrorCode::EngineDown => (
            "Движок остановился",
            "Обход включён, но движок (winws или nfqws) остановился.",
            "Выполните iolitctl off, затем iolitctl on. Если движок остановится снова, \
             запустите iolitctl doctor и сохраните отчёт.",
        ),
        ErrorCode::EngineFiles => (
            "Нет файлов движка",
            "Нет файлов движка или стратегий. В Windows их часто удаляет антивирус.",
            "Добавьте папку Iolit в исключения антивируса и установите программу заново \
             (на роутере поставьте архив ещё раз).",
        ),
        ErrorCode::WdBusy => (
            "WinDivert занят",
            "Драйвер WinDivert в Windows загружен другой программой, обычно старым zapret \
             или GoodbyeDPI.",
            "Закройте её, запустите «Iolit — остановить WinDivert» из меню «Пуск» и включите обход. \
             Если не помогло, выберите «Перезагрузку», а не «Завершение работы».",
        ),
        ErrorCode::WdDisabled => (
            "WinDivert отключён",
            "Служба драйвера WinDivert отключена в Windows, обычно чистильщиком или скриптом \
             удаления другого zapret. Пока она отключена, обход не запускается.",
            "Запустите «Iolit — остановить WinDivert» из меню «Пуск» и включите обход: драйвер \
             зарегистрируется заново. Свой драйвер Iolit включает сам.",
        ),
        ErrorCode::BypassConflict => (
            "Другая программа обхода",
            "Запущена другая программа обхода, а две такие мешают друг другу.",
            "Закройте или удалите лишнюю.",
        ),
        ErrorCode::DnsBlocked => (
            "DNS не находит адреса",
            "Системный DNS не находит адрес YouTube. Обычно провайдер блокирует или \
             подменяет адреса, и обход тут не поможет.",
            "Настройте безопасный DNS в браузере, в подключении или в systemd-resolved, \
             на роутере в самом OpenWrt. В Windows 11 есть переключатель в «Настройках».",
        ),
        ErrorCode::DnsSecure => (
            "Защищённый DNS не отвечает",
            "Защищённый DNS включён, но адреса всё равно не находятся.",
            "Выключите защищённый DNS в «Настройках» и включите снова: программа возьмёт \
             первый сервер, который ответит.",
        ),
        ErrorCode::NftMissing => (
            "Нет доступа к nftables",
            "Служба не может прочитать таблицы nftables.",
            "Проверьте, что nft установлен и служба работает от root.",
        ),
        ErrorCode::NftTable => (
            "Таблица обхода не на месте",
            "Таблицы обхода нет, хотя обход включён, или она осталась после выключения.",
            "Выключите и включите обход. Оставшаяся таблица обычно значит, что стоит ещё \
             одна установка обхода.",
        ),
        ErrorCode::QueueMissing => (
            "Нет очереди пакетов",
            "Очередь пакетов ядра (nfnetlink_queue) недоступна.",
            "Выполните sudo modprobe nfnetlink_queue. На OpenWrt установите kmod-nft-queue.",
        ),
        ErrorCode::QueueBusy => (
            "Очередь 200 занята",
            "Очередь 200 занята другим nfqws, или её никто не обслуживает, хотя движок \
             запущен.",
            "Остановите другой nfqws, затем выключите и включите обход.",
        ),
        ErrorCode::StrategyNone => (
            "Стратегия не нашлась",
            "Ни одна стратегия не прошла все проверки. Прежняя настройка восстановлена.",
            "Запустите iolitctl doctor: если там DNS-BLOCKED, сначала исправьте DNS. Иначе \
             сохраните отчёт: возможно, вашему провайдеру нужна новая стратегия.",
        ),
        ErrorCode::TgPort => (
            "Порт 1443 занят",
            "Порт 1443 занят, скорее всего оригинальным TG WS Proxy.",
            "Закройте другой прокси: такой же уже встроен в Iolit.",
        ),
        ErrorCode::WebToken => (
            "Нет доступа к странице роутера",
            "У браузера нет действующего ключа к странице роутера.",
            "На роутере выполните iolitctl web и откройте новую ссылку на этом устройстве.",
        ),
        ErrorCode::PfRules => (
            "Правила pf не совпадают с обходом",
            "Правил обхода в pf нет, хотя движок запущен, или они остались при выключенном обходе.",
            "Выключите и включите обход. Если не помогло, перезапустите Mac.",
        ),
        ErrorCode::NetUplink => (
            "Нет сети для обхода",
            "Не найден роутер с адресом IPv4: обход на Mac работает через проводную сеть или Wi-Fi с IPv4.",
            "Подключитесь к сети с роутером и включите обход снова.",
        ),
    };
    Explanation {
        title,
        meaning,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_read_in_any_case_and_with_brackets() {
        for code in ErrorCode::ALL {
            assert_eq!(parse(code.as_str()), Some(code));
            assert!(!explain(code).action.is_empty());
        }
        assert_eq!(parse("[wd-busy]"), Some(ErrorCode::WdBusy));
        assert_eq!(parse("nope"), None);
    }
}
