//! All texts of the interface in every language.
//!
//! Both translations of a text stand next to each other, and the compiler makes sure that none is missing.
//! `{0}`, `{1}` and so on are filled in by [`fill`].

use serde::{Deserialize, Deserializer, Serialize};

/// Language of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum Language {
    /// English, the default.
    #[default]
    #[serde(rename = "en")]
    English,
    /// Ukrainian.
    #[serde(rename = "uk")]
    Ukrainian,
}

impl Language {
    /// Texts in this language.
    pub const fn texts(self) -> &'static Texts {
        match self {
            Self::English => &ENGLISH,
            Self::Ukrainian => &UKRAINIAN,
        }
    }
}

impl<'de> Deserialize<'de> for Language {
    /// An unknown language in the settings file is not an error: the default is used.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Ok(if code == "uk" { Self::Ukrainian } else { Self::English })
    }
}

/// Replaces `{0}`, `{1}` and so on with the arguments.
pub fn fill(template: &str, arguments: &[&str]) -> String {
    let mut result = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let (before, placeholder) = rest.split_at(start);
        result.push_str(before);
        let index = placeholder[1..]
            .find('}')
            .and_then(|end| placeholder[1..=end].parse::<usize>().ok().map(|index| (index, end + 2)));
        if let Some((index, length)) = index {
            result.push_str(arguments.get(index).copied().unwrap_or_default());
            rest = &placeholder[length..];
        } else {
            result.push('{');
            rest = &placeholder[1..];
        }
    }
    result.push_str(rest);
    result
}

macro_rules! texts {
    ($($name:ident: $english:literal, $ukrainian:literal;)+) => {
        /// Every text of the interface in one language.
        #[derive(Debug)]
        #[expect(missing_docs, reason = "the texts speak for themselves")]
        pub struct Texts {
            $(pub $name: &'static str,)+
        }

        static ENGLISH: Texts = Texts { $($name: $english,)+ };
        static UKRAINIAN: Texts = Texts { $($name: $ukrainian,)+ };

        #[cfg(test)]
        const ALL: &[(&str, &str, &str)] = &[$((stringify!($name), $english, $ukrainian),)+];
    };
}

texts! {
    date_format: "%b %-d, %H:%M", "%d.%m %H:%M";
    watts: "{0} W", "{0} Вт";
    watt_hours: "{0} Wh", "{0} Вт·год";
    watt_unit: "W", "Вт";
    seconds: "{0} s", "{0} с";
    unknown: "unknown", "невідомо";
    minutes: "{0} min", "{0} хв";
    hours: "{0} h", "{0} год";
    hours_and_minutes: "{0} h {1} min", "{0} год {1} хв";
    under_five_minutes: "less than 5 min", "менше ніж 5 хв";
    over_two_days: "more than 2 days", "понад 2 доби";
    charge_label: "Charge", "Заряд";
    load_label: "Load", "Споживання";
    solar_label: "Solar", "Сонце";
    from_grid_label: "From grid", "З мережі";
    to_grid_label: "To grid", "У мережу";
    chart_last_hour: "{0}, last hour", "{0} за годину";
    chart_last_hours: "{0}, last {1} h", "{0} за {1} год";
    chart_scale: "scale 0–{0} {1}", "шкала 0–{0} {1}";
    chart_no_data: "no data yet", "даних поки немає";
    gauge_tip:
        "The mark shows the {0}% reserve. Around this level the battery cuts power to the load.",
        "Позначка показує резерв {0}%. Приблизно на цьому рівні батарея вимикає навантаження.";
    state_connecting: "Connecting…", "З’єднання…";
    state_stale: "Data is out of date", "Дані застаріли";
    state_charging: "Charging", "Заряджається";
    state_grid: "Grid power", "Від мережі";
    state_battery: "Battery power", "Від батареї";
    state_solar: "Solar power", "Від сонця";
    state_empty: "Battery is empty", "Батарея розряджена";
    state_exporting: "Feeding the grid", "Віддає в мережу";
    state_idle: "Idle", "Очікування";
    since: "{0} since {1}", "{0} з {1}";
    time_until: "lasts until {0}", "вистачить до {0}";
    time_to_reserve: "down to the {0}% reserve", "до резерву {0}%";
    time_to_full: "to 100%, charging at {0}", "до 100%, потужність {0}";
    time_waiting_to_charge: "Waiting to charge", "Чекає на заряджання";
    time_below_reserve: "charge is below the {0}% reserve", "заряд нижчий за резерв {0}%";
    time_fully_charged: "Fully charged", "Заряджена";
    time_standby: "Standby", "В очікуванні";
    time_unused: "the battery is not being used", "заряд не витрачається";
    time_tip_below_reserve: "Charge is below the {0}% reserve", "Заряд нижчий за резерв {0}%";
    time_tip_usable:
        "Available above the {0}% reserve: ≈ {1}, allowing for 15% losses\n\nHow long it lasts:",
        "Доступно до резерву {0}%: ≈ {1} з урахуванням втрат 15%\n\nНа скільки вистачить:";
    left: "about {0} left", "вистачить приблизно на {0}";
    left_under_five_minutes: "less than 5 min left", "вистачить менше ніж на 5 хв";
    left_over_two_days: "more than 2 days left", "вистачить більше ніж на 2 доби";
    left_unknown: "time left unknown", "час роботи невідомий";
    footer_updating: "updating…", "оновлення…";
    footer_paused: "paused", "пауза";
    footer_firmware: "firmware {0}", "мікропрограма {0}";
    footer_mode: "{0} mode", "режим {0}";
    footer_mode_in_app: "mode: see the app", "режим: див. у застосунку";
    footer_manual_tip:
        "The battery itself reports Manual mode, even if the app shows UPS. If the battery has to back up the power, turn on UPS again: ⋯ → Battery mode.",
        "Батарея сама повідомляє режим Manual, навіть якщо застосунок показує UPS. Якщо потрібне резервне живлення, увімкніть UPS ще раз: ⋯ → Режим батареї.";
    footer_tip:
        "Replies since the start: {0} of {1}, {2} ms on average.",
        "Відповідей від запуску: {0} з {1}, у середньому {2} мс.";
    period_active: "Charged since {0}: {1} · {2}", "Заряджено з {0}: {1} · {2}";
    period_last: "Last charge {0}–{1}: {2} · {3}", "Заряджання {0}–{1}: {2} · {3}";
    period_since_grid_back: "Since grid power came back", "Відтоді як з’явилася мережа";
    period_since_first_reading:
        "Since the first reading (the widget did not see the start)",
        "Від першого вимірювання (початку віджет не бачив)";
    period_tip:
        "{0}: {1}% → {2}% in {3}\nTaken from the grid: {4}\nUsed by the load: ≈ {5}\nWent into the battery: ≈ {6}\nBy energy this is ≈ {7} of charge, allowing for 10% losses",
        "{0}: {1}% → {2}% за {3}\nВзято з мережі: {4}\nСпожито навантаженням: ≈ {5}\nНадійшло в батарею: ≈ {6}\nЗа енергією це ≈ {7} заряду з урахуванням втрат 10%";
    period_start_estimated:
        "The widget was not running at the start, so the start time is estimated from the battery’s own counter.",
        "На початку віджет не працював, тому час початку оцінено за лічильником батареї.";
    check_inconsistent: "Percentage is off: {0}, expected {1}", "Відсоток не відповідає енергії: {0}, а не {1}";
    check_jump: "Jump {0}→{1}% at {2}: percentage recalculated", "Стрибок {0}→{1}% о {2}: відсоток перераховано";
    check_consistent:
        "Percentage matches energy: {0} (expected {1})",
        "Відсоток відповідає енергії: {0} (очікувано {1})";
    check_pending: "Charge check: needs {0}%, {1} so far", "Перевірка заряду: потрібно {0}%, поки що {1}";
    check_span: " (period: {0})", " (період: {0})";
    check_tip:
        "Compares the change in percentage with the energy that passed through the battery{0}. Tolerance: 25%.\nThis reveals jumps and a wrong counting rate, but not an offset: only a full charge to 100% gives a reference point.\nLast time at 100%: {1}.",
        "Порівнює зміну відсотка з енергією, що пройшла через батарею{0}. Допуск: 25%.\nТак видно стрибки й неправильну швидкість обліку, але не зсув: точку відліку дає лише повне заряджання до 100%.\nВостаннє 100%: {1}.";
    check_never_full: "not yet while the widget was running", "за час роботи віджета ще не було";
    event_firmware: "Firmware updated: {0} → {1}", "Мікропрограму оновлено: {0} → {1}";
    event_firmware_text:
        "Battery control is now available in the widget menu.",
        "Керування батареєю тепер доступне в меню віджета.";
    event_mode: "Mode changed: {0} → {1}", "Режим змінено: {0} → {1}";
    event_mode_text:
        "The battery is no longer in UPS mode, even if the app shows it. Turn UPS on again if you need backup power.",
        "Батарея вже не в режимі UPS, навіть якщо застосунок його показує. Увімкніть UPS ще раз, якщо потрібне резервне живлення.";
    event_jump: "Charge jumped: {0}% → {1}%", "Заряд стрибнув: {0}% → {1}%";
    event_jump_text:
        "That much energy could not have passed: the battery recalculated the percentage.",
        "Стільки енергії пройти не могло: батарея перерахувала відсоток.";
    event_outage: "The power seems to be out", "Імовірно, зникло світло";
    event_outage_text: "Running on battery: {0}%, {1}.", "Живлення від батареї: {0}%, {1}.";
    event_grid_back: "Grid power is back", "Електропостачання відновлено";
    event_grid_back_text: "Charge: {0}%.", "Заряд: {0}%.";
    event_critical: "Battery almost empty: {0}%", "Батарея майже розряджена: {0}%";
    event_low: "Battery at {0}%", "Заряд батареї: {0}%";
    event_low_text: "Running on battery, {0}.", "Живлення від батареї, {0}.";
    event_computer_power_lost: "This computer lost external power", "Комп’ютер утратив зовнішнє живлення";
    event_computer_power_lost_text: "Battery: {0}%, mode: {1}.", "Батарея: {0}%, режим: {1}.";
    event_computer_power_back:
        "External power of this computer is back after {0}",
        "Зовнішнє живлення комп’ютера відновлено за {0}";
    card_open: "Open widget", "Відкрити віджет";
    card_load_from_grid: "Load {0} · from grid {1}", "Споживання {0} · з мережі {1}";
    card_load_to_grid: "Load {0} · to grid {1}", "Споживання {0} · у мережу {1}";
    card_solar: " · solar {0}", " · сонце {0}";
    card_as_of: "as of {0}", "станом на {0}";
    tray_tip: "{0}% · {1}\nLoad {2} {3}", "{0}% · {1}\nСпоживання {2} {3}";
    status_summary:
        "Battery {0}% ({1}). {2}. Load {3}. {4}, {5}.",
        "Батарея {0}% ({1}). {2}. Споживання {3}. {4}, {5}.";
    menu_hide: "Hide to the notification area", "Сховати в область сповіщень";
    menu_title: "Menu", "Меню";
    menu_refresh: "Refresh now", "Оновити зараз";
    menu_copy: "Copy status", "Копіювати стан";
    menu_history: "Open history (CSV)", "Відкрити історію (CSV)";
    menu_event_log: "Event log", "Журнал подій";
    menu_diagnostics: "Diagnostics", "Діагностика";
    menu_error_log: "Error log", "Журнал помилок";
    menu_report: "Create a report", "Створити звіт";
    menu_mode: "Battery mode", "Режим батареї";
    menu_mode_confirm: "Switch to {0} mode?", "Увімкнути режим {0}?";
    menu_discharge_depth: "Depth of discharge", "Глибина розряду";
    menu_discharge_depth_item: "{0}% (reserve {1}%)", "{0}% (резерв {1}%)";
    menu_discharge_depth_confirm:
        "Set the depth of discharge to {0}%? The battery will cut power to the load at {1}%.",
        "Установити глибину розряду {0}%? Батарея вимкне навантаження, коли заряд знизиться до {1}%.";
    menu_led: "Panel light", "Підсвічування панелі";
    menu_led_on_confirm: "Turn on the panel light?", "Увімкнути підсвічування панелі?";
    menu_led_off_confirm: "Turn off the panel light?", "Вимкнути підсвічування панелі?";
    menu_needs_firmware: "Battery control: needs firmware {0}+", "Керування батареєю: потрібна мікропрограма {0}+";
    menu_reserve: "Reserve for time estimates", "Резерв для розрахунку часу";
    menu_interval: "Polling interval", "Інтервал опитування";
    menu_pause: "Pause", "Пауза";
    menu_address: "Battery address…", "Адреса батареї…";
    menu_notifications: "Notifications", "Сповіщення";
    menu_card: "Card in the notification center", "Картка в центрі сповіщень";
    menu_layer: "Window position", "Розташування вікна";
    menu_layer_desktop: "On the desktop", "На робочому столі";
    menu_layer_normal: "Normal window", "Звичайне вікно";
    menu_layer_top: "Always on top", "Поверх усіх вікон";
    menu_solar: "Solar tile", "Блок «Сонце»";
    menu_compact: "Compact view", "Компактний вигляд";
    menu_transparency: "Transparency", "Прозорість";
    menu_transparency_none: "None", "Немає";
    menu_auto_start: "Start with Windows", "Запускати разом із Windows";
    menu_language: "Language (Мова)", "Мова (Language)";
    menu_exit: "Exit", "Вийти";
    menu_batteries: "Batteries", "Батареї";
    menu_add: "Add a battery…", "Додати батарею…";
    menu_rename: "Rename…", "Перейменувати…";
    menu_remove: "Remove from the widget…", "Прибрати з віджета…";
    menu_remove_confirm:
        "Remove {0} from the widget? The battery itself keeps working, and its history stays in a file.",
        "Прибрати {0} з віджета? Сама батарея працюватиме далі, а її історія залишиться у файлі.";
    add_searching: "Looking for batteries…", "Пошук батарей…";
    add_done: "Batteries added: {0}", "Додано батарей: {0}";
    add_text:
        "No other battery was found. If it is on this network, enter its IP address, for example 192.168.1.50.\n\nLocal API (Open API) must be turned on for every battery in the Marstek app.",
        "Іншої батареї не знайдено. Якщо вона в цій мережі, введіть її IP-адресу, наприклад 192.168.1.50.\n\nУ застосунку Marstek Local API (Open API) має бути ввімкнено для кожної батареї.";
    name_title: "Battery name", "Назва батареї";
    name_text:
        "Name for {0}, for example the room where it stands. Leave the field empty to show the model.",
        "Назва для {0}, наприклад кімната, де стоїть батарея. Залиште поле порожнім, щоб показувати модель.";
    all_batteries: "All batteries", "Усі батареї";
    all_batteries_tip:
        "All batteries together: {0} stored, load {1}, from the grid {2}",
        "Усі батареї разом: запас {0}, споживання {1}, з мережі {2}";
    named_event: "{0}: {1}", "{0}: {1}";
    address_title: "Battery address", "Адреса батареї";
    address_text:
        "Battery IP address, for example 192.168.1.50. Leave the field empty to let the widget find the battery itself.\n\nLocal API (Open API) must be turned on for the battery in the Marstek app, and the computer must be on the same network.",
        "IP-адреса батареї, наприклад 192.168.1.50. Залиште поле порожнім, щоб віджет знайшов батарею сам.\n\nУ застосунку Marstek для батареї має бути ввімкнено Local API (Open API), а комп’ютер має бути в тій самій мережі.";
    address_invalid: "Enter four numbers separated by dots.", "Введіть чотири числа, розділені крапками.";
    save: "Save", "Зберегти";
    error_busy:
        "The widget is polling the battery right now. Try again in a few seconds.",
        "Віджет зараз опитує батарею. Спробуйте ще раз за кілька секунд.";
    error_rejected: "The battery rejected the command.", "Батарея відхилила команду.";
    error_command_no_reply:
        "No reply. The command may still have worked: check in the app.",
        "Відповідь не надійшла. Команда могла спрацювати: перевірте в застосунку.";
    error_not_found:
        "Battery not found. You can set its address in the ⋯ menu",
        "Батарею не знайдено. Адресу можна вказати в меню ⋯";
    error_different_battery: "A different battery answers at this address", "За цією адресою відповідає інша батарея";
    error_missing_charge: "The battery did not report its charge level", "Батарея не повідомила рівень заряду";
    error_unreadable_request: "The battery could not read the request", "Батарея не розпізнала запит";
    error_invalid_address: "Invalid battery IP address", "Неправильна IP-адреса батареї";
    error_no_reply: "The battery is not responding", "Батарея не відповідає";
    app_description: "Charge and load of a Marstek home battery", "Заряд і споживання домашньої батареї Marstek";
    setup_confirm:
        "Install Marstek Widget?\n\nIt shows the charge and load of your Marstek battery and starts together with Windows. Administrator rights are not needed.\n\nBefore you continue, turn on Local API (Open API) for the battery in the Marstek app and connect the computer to the same network. The widget will find the battery itself.",
        "Установити Marstek Widget?\n\nВін показує заряд і споживання батареї Marstek та запускається разом із Windows. Права адміністратора не потрібні.\n\nСпершу ввімкніть для батареї Local API (Open API) у застосунку Marstek і під’єднайте комп’ютер до тієї самої мережі. Віджет знайде батарею сам.";
    setup_failed: "Installation failed: {0}", "Не вдалося встановити: {0}";
    setup_remove_confirm:
        "Remove Marstek Widget? History and settings will stay in %APPDATA%\\MarstekWidget.",
        "Видалити Marstek Widget? Історія та налаштування залишаться в %APPDATA%\\MarstekWidget.";
    menu_animations: "Animations", "Анімація";
    setup_replace_confirm:
        "Version {0} is already installed. Replace it with version {1}?",
        "Версію {0} вже встановлено. Замінити її версією {1}?";
    update_done: "Marstek Widget has been updated", "Marstek Widget оновлено";
    update_done_text: "Version {0}. Settings and history are kept.", "Версія {0}. Налаштування та історію збережено.";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<&str> {
        let mut found: Vec<&str> = text
            .split('{')
            .skip(1)
            .filter_map(|part| part.split('}').next())
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    #[test]
    fn translations_have_the_same_placeholders() {
        for (name, english, ukrainian) in ALL {
            assert_eq!(placeholders(english), placeholders(ukrainian), "{name}");
            assert!(!english.is_empty() && !ukrainian.is_empty(), "{name}");
        }
    }

    #[test]
    fn fill_replaces_only_placeholders() {
        assert_eq!(fill("{1} of {0}, {1}", &["a", "b"]), "b of a, b");
        assert_eq!(fill("{0} {5} {x} {", &["a"]), "a  {x} {");
        assert_eq!(fill("no arguments", &[]), "no arguments");
    }
}
