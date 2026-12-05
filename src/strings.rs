//! UI text in Russian, English and French. The panel labels (TIME, CPU TEMP. …) stay English, as on the case.

use std::sync::atomic::{AtomicU8, Ordering};

pub const RU: u8 = 0;
pub const EN: u8 = 1;
pub const FR: u8 = 2;
pub const COUNT: u8 = 3;

static LANG: AtomicU8 = AtomicU8::new(EN);

pub fn set_lang(lang: u8) {
    LANG.store(lang % COUNT, Ordering::Relaxed);
}

fn t(ru: &'static str, en: &'static str, fr: &'static str) -> &'static str {
    match LANG.load(Ordering::Relaxed) {
        RU => ru,
        FR => fr,
        _ => en,
    }
}

pub fn screen_connected() -> &'static str {
    t("Экран подключён", "Screen connected", "Écran connecté")
}
pub fn screen_off() -> &'static str {
    t("Экран выключен", "Screen off", "Écran éteint")
}
pub fn screen_not_found() -> &'static str {
    t("Экран не найден", "Screen not found", "Écran introuvable")
}
pub fn autostart() -> &'static str {
    t("Автозапуск", "Autostart", "Démarrage auto")
}
pub fn screen() -> &'static str {
    t("Экран", "Screen", "Écran")
}
pub fn open() -> &'static str {
    t("Открыть", "Open", "Ouvrir")
}
pub fn show_on_screen() -> &'static str {
    t("Показ на экране", "Show on screen", "Afficher sur l'écran")
}
pub fn fahrenheit() -> &'static str {
    t("Фаренгейты", "Fahrenheit", "Fahrenheit")
}
pub fn refresh_rate() -> &'static str {
    t("Обновление", "Refresh", "Rafraîchissement")
}
pub fn decimal_separator() -> &'static str {
    t(",", ".", ",")
}
pub fn exit() -> &'static str {
    t("Выход", "Exit", "Quitter")
}
pub fn quit() -> &'static str {
    t("Выгрузить из памяти", "Quit and unload", "Quitter et décharger")
}
pub fn refresh_sensors() -> &'static str {
    t("Обновить список датчиков", "Refresh sensor list", "Actualiser les capteurs")
}
pub fn sensors_loading() -> &'static str {
    t("Датчики ещё загружаются…", "Sensors are still loading…", "Chargement des capteurs…")
}
pub fn no_sensors() -> &'static str {
    t("Подходящих датчиков нет", "No matching sensors", "Aucun capteur adapté")
}
pub fn autostart_failed() -> &'static str {
    t("Не удалось изменить автозапуск.", "Couldn't change autostart.", "Impossible de modifier le démarrage auto.")
}
pub fn language_button() -> &'static str {
    t("RU", "EN", "FR")
}
pub fn running_for_another_user() -> &'static str {
    t(
        "Jonsbo D34 Mon RS уже запущен у другого пользователя этого ПК, экран корпуса работает от него.",
        "Jonsbo D34 Mon RS is already running for another user of this PC; the case screen is driven from there.",
        "Jonsbo D34 Mon RS est déjà lancé par un autre utilisateur de ce PC ; l'écran du boîtier est piloté depuis sa session.",
    )
}
pub fn other_app_running() -> &'static str {
    t(
        "Запущен другой Jonsbo D34 Mon: два приложения не могут управлять экраном одновременно. Закройте его и попробуйте снова.",
        "Another Jonsbo D34 Mon is running: two apps can't drive the screen at once. Quit it, then try again.",
        "Un autre Jonsbo D34 Mon est lancé : deux applis ne peuvent pas piloter l'écran en même temps. Quitte-le, puis réessaie.",
    )
}

/// Error codes from the monitor; anything else is shown as is.
pub fn error(code: &str) -> String {
    match code {
        "pawnio" => t(
            "Нет драйвера PawnIO: без температуры CPU",
            "No PawnIO driver: no CPU temperature",
            "Pilote PawnIO absent : pas de température CPU",
        )
        .into(),
        "nocputemp" => t("Температура CPU недоступна", "CPU temperature unavailable", "Température CPU indisponible").into(),
        "cpu" => {
            t("Этот процессор не поддерживается", "This CPU isn't supported for temperature", "Température non prise en charge pour ce CPU")
                .into()
        }
        other => other.into(),
    }
}

/// Display title of a sensor: the generated ones are translated, the hardware ones keep their usual names.
pub fn option_title(key: &str, title: &str) -> String {
    match key {
        "cpu:cores:max" => t("Максимум по ядрам", "Highest core clock", "Fréquence du cœur le plus rapide").into(),
        "cpu:clock:windows" => t("Средняя частота (Windows)", "Average clock (Windows)", "Fréquence moyenne (Windows)").into(),
        _ => title.into(),
    }
}

/// settings.ini value for a language.
pub fn code(lang: u8) -> &'static str {
    match lang {
        RU => "ru",
        FR => "fr",
        _ => "en",
    }
}

pub fn from_code(code: &str) -> u8 {
    match code {
        "ru" => RU,
        "fr" => FR,
        _ => EN,
    }
}

/// Russian for Russian/Ukrainian/Belarusian Windows, French for French Windows, English otherwise.
pub fn system_default() -> u8 {
    let primary = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF;
    match primary {
        0x19 | 0x22 | 0x23 => RU,
        0x0C => FR,
        _ => EN,
    }
}
