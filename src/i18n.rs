//! Display language is local to each installation. Peer labels, window
//! titles, app names, files and clipboard content are never translated.
use crate::peers::atomic;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSString};
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Language {
    System,
    English,
    Russian,
}
pub const OPTIONS: [Language; 3] = [Language::System, Language::English, Language::Russian];
static CHOICE: AtomicU8 = AtomicU8::new(0);
static ACTIVE: AtomicU8 = AtomicU8::new(Language::Russian as u8);
impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => crate::t!("System", "Как в macOS"),
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::System => "auto",
            Self::English => "en",
            Self::Russian => "ru",
        }
    }
}
fn preferred<'a>(locales: impl Iterator<Item = &'a str>) -> Language {
    for name in locales {
        let prefix = name.split(['-', '_']).next().unwrap_or_default();
        if prefix.eq_ignore_ascii_case("ru") {
            return Language::Russian;
        }
        if prefix.eq_ignore_ascii_case("en") {
            return Language::English;
        }
    }
    Language::English
}
fn system() -> Language {
    let raw: objc2::rc::Retained<NSArray<NSString>> =
        unsafe { msg_send![class!(NSLocale), preferredLanguages] };
    let names = raw.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    preferred(names.iter().map(String::as_str))
}
pub fn apply(choice: Language) {
    let active = if choice == Language::System {
        system()
    } else {
        choice
    };
    ACTIVE.store(active as u8, Ordering::Relaxed);
    CHOICE.store(choice as u8, Ordering::Relaxed);
}
pub fn current() -> Language {
    OPTIONS[CHOICE.load(Ordering::Relaxed) as usize]
}
pub fn load(folder: &Path) {
    let pref = std::fs::read_to_string(folder.join("language")).unwrap_or_default();
    apply(
        OPTIONS
            .into_iter()
            .find(|l| l.code() == pref.trim())
            .unwrap_or(Language::System),
    );
}
pub fn change(folder: &Path, choice: Language) -> io::Result<()> {
    atomic(&folder.join("language"), choice.code().as_bytes())?;
    apply(choice);
    Ok(())
}
#[inline]
pub fn english() -> bool {
    ACTIVE.load(Ordering::Relaxed) == Language::English as u8
}

/// Both variants are checked by the Rust compiler. Text in the two
/// languages stays adjacent, including arguments to dynamic messages.
#[macro_export]
macro_rules! t {
    ($en:literal,$ru:literal $(,)?) => {
        if $crate::i18n::english() {
            $en
        } else {
            $ru
        }
    };
}
#[macro_export]
macro_rules! tf{
    ($en:literal,$ru:literal $(,$item:expr)* $(,)?)=>{
        if $crate::i18n::english(){format!($en $(,$item)*)}else{format!($ru $(,$item)*)}
    };
}

pub fn windows(count: usize) -> String {
    let key = if english() {
        if count == 1 {
            "window"
        } else {
            "windows"
        }
    } else if (11..=14).contains(&(count % 100)) {
        "окон"
    } else {
        match count % 10 {
            1 => "окно",
            2..=4 => "окна",
            _ => "окон",
        }
    };
    format!("{count} {key}")
}

/// Protocol 2 also supports older, Russian-only hosts. Keep error codes and
/// strings in the transport stable, and translate only at the UI boundary.
pub fn message(s: &str) -> std::borrow::Cow<'_, str> {
    if !english() {
        return s.into();
    }
    match s {
        "Bonjour недоступен" => "Bonjour unavailable".into(),
        "Bonjour прерван" => "Bonjour interrupted".into(),
        "Bridge пока недоступен" => "Bridge is unavailable".into(),
        "macOS не запустила приложение. Проверь его на удалённом экране." => {
            "macOS couldn’t start the app. Check the remote screen.".into()
        }
        "Аппаратный декодер" => "Hardware decoder".into(),
        "Архив повреждён" => "Damaged archive".into(),
        "Битрейт" => "Bit rate".into(),
        "Буфер помечен как конфиденциальный" => {
            "This clipboard item is marked as confidential".into()
        }
        "В папке слишком много файлов с таким именем" => {
            "Too many files with the same name in this folder".into()
        }
        "Видеобуфер" => "Video buffer".into(),
        "Видеокадр" => "Video frame".into(),
        "Возвращена предыдущая версия" => {
            "Previous version restored".into()
        }
        "Восстанавливаю связь" => "Reconnecting".into(),
        "Впереди другое окно приложения. Выбери его через «…»." => {
            "Another window of this app is in front. Choose it from the “…” menu.".into()
        }
        "Выбери обычный файл" => "Choose a regular file".into(),
        "Выбери окно" => "Select a window".into(),
        "Данные видео" => "Video data".into(),
        "Декодирование" => "Decoding".into(),
        "Дисплей недоступен" => "Display unavailable".into(),
        "Для автообновлений нужна постоянная подпись разработчика" => {
            "Automatic updates require a consistent developer signature".into()
        }
        "Для другого окна открой отдельный сеанс" => {
            "Open another session for a different window".into()
        }
        "Для управления включи «Универсальный доступ»" => {
            "Enable Accessibility to control this Mac".into()
        }
        "Для этой сборки нет канала обновлений" => {
            "This build has no update channel".into()
        }
        "Другое приложение или версия" => {
            "Wrong application or version".into()
        }
        "Запуск кодировщика" => "Starting encoder".into(),
        "Захват остановлен" => "Capture stopped".into(),
        "Используй подтверждение на экране" => {
            "Confirm on screen".into()
        }
        "Канал отключён" => "Channel disabled".into(),
        "Картинка 1.png" => "Image 1.png".into(),
        "Ключ этого Мака изменился" => "This Mac’s key has changed".into(),
        "Кодирование" => "Encoding".into(),
        "Контрольная сумма не совпала" => "Checksum mismatch".into(),
        "Лишние данные" => "Unexpected data".into(),
        "Мак не ответил вовремя" => "Mac timed out".into(),
        "Можно передать файл до 4 ГБ" => "Send a file up to 4 GB".into(),
        "На Маке не разрешена" => "Not allowed on the Mac".into(),
        "На Маке не разрешена запись экрана" => {
            "Screen Recording is not allowed on the Mac".into()
        }
        "На Маке открыто подтверждение macOS. Открой его экран через «…»." => {
            "macOS needs confirmation. Use “…” to open the full screen.".into()
        }
        "На этом Маке нужно разрешить запись экрана для Myness Bridge" => {
            "Allow Screen Recording for Myness Bridge on this Mac".into()
        }
        "Название службы" => "Service name".into(),
        "Не прошла проверка изменения размера" => {
            "Resize check failed".into()
        }
        "Не удалось выбрать окно. Нажми на него ещё раз." => {
            "Couldn’t select the window. Click it again.".into()
        }
        "Не удалось вывести окно вперёд. Открой экран через «…»." => {
            "Couldn’t bring the window forward. Open the screen from the “…” menu.".into()
        }
        "Не удалось выполнить действие" => "Action failed".into(),
        "Не удалось загрузить обновление" => {
            "Couldn’t download the update".into()
        }
        "Не удалось объявить Myness" => "Couldn’t announce Myness".into(),
        "Не удалось открыть папку для передачи" => {
            "Couldn’t open the transfer folder".into()
        }
        "Не удалось передать буфер" => "Couldn’t share the clipboard".into(),
        "Не удалось подтвердить соединение" => {
            "Couldn’t verify the connection".into()
        }
        "Не удалось получить окно. Проверь разрешение на запись экрана." => {
            "Couldn’t capture the window. Check Screen Recording access.".into()
        }
        "Не удалось создать ключ" => "Couldn’t create a key".into(),
        "Не хватает места на Маке" => "Not enough space on the Mac".into(),
        "Не хватает прав macOS" => "macOS permission required".into(),
        "Неверная версия" => "Invalid version".into(),
        "Неверная длина файла" => "Invalid file length".into(),
        "Неверная запись" => "Invalid record".into(),
        "Неверные данные релиза" => "Invalid release data".into(),
        "Неверный заголовок" => "Invalid header".into(),
        "Неверный исполняемый файл" => "Invalid executable".into(),
        "Неверный ключ" => "Invalid key".into(),
        "Неверный кодек" => "Invalid codec".into(),
        "Неверный путь" => "Invalid path".into(),
        "Незаявленная передача" => "Unexpected transfer".into(),
        "Неизвестный пакет" => "Unknown packet".into(),
        "Неизвестный путь" => "Unknown path".into(),
        "Неизвестный файл" => "Unknown file".into(),
        "Некорректный размер пакета" => "Invalid packet size".into(),
        "Неполные данные" => "Incomplete data".into(),
        "Неполный заголовок" => "Incomplete header".into(),
        "Неполный кадр" => "Incomplete frame".into(),
        "Нет видеоданных" => "No video data".into(),
        "Нет дисплея" => "No display".into(),
        "Нет ключа" => "No key".into(),
        "Нет ответа от захвата экрана" => "Screen capture timed out".into(),
        "Нет параметров кодека" => "No codec parameters".into(),
        "Нет передачи" => "No transfer".into(),
        "Нет подписи" => "No signature".into(),
        "Нет потока" => "No stream".into(),
        "Нет системной энтропии" => "System entropy unavailable".into(),
        "Ничего не скопировано" => "Nothing copied".into(),
        "Нужен Myness Bridge" => "Myness Bridge required".into(),
        "Нужен идентификатор окна" => "Window ID required".into(),
        "Обнови Myness" => "Update Myness".into(),
        "Обнови Myness и Bridge до совместимых версий" => {
            "Update Myness and Bridge to compatible versions".into()
        }
        "Ожидалась команда" => "Expected a command".into(),
        "Ожидание опорного кадра" => "Waiting for a key frame".into(),
        "Окно закрыто" => "Window closed".into(),
        "Окно закрыто. Обнови список." => {
            "Window closed. Refresh the list.".into()
        }
        "Окно не отдаёт кадры" => "The window isn’t sending frames".into(),
        "Окно не отдаёт кадры. Проверь, что оно открыто." => {
            "No new frames. Check that the window is open.".into()
        }
        "Окно пока открыто. Проверь, нужно ли сохранить документ." => {
            "The window is still open. Check for a save prompt.".into()
        }
        "Окно пока скрыто. Подними его через «…»." => {
            "The window is hidden. Bring it forward from the “…” menu.".into()
        }
        "Окно уже закрыто" => "Window already closed".into(),
        "Окно уже закрыто или скрыто" => {
            "Window already closed or hidden".into()
        }
        "Открой Myness Bridge на другом Маке и включи сопряжение" => {
            "Open Myness Bridge on the other Mac and enable pairing".into()
        }
        "Ошибка ключа" => "Key error".into(),
        "Ошибка ключа Мака" => "Mac key error".into(),
        "Ошибка открытого ключа" => "Public key error".into(),
        "Ошибка подписи" => "Signature error".into(),
        "Папка только для чтения" => "Read-only folder".into(),
        "Передан неполный файл" => "File incomplete".into(),
        "Передача не подтверждена" => "Transfer not confirmed".into(),
        "Передача прервана" => "Transfer interrupted".into(),
        "Повреждён пакет" => "Corrupt packet".into(),
        "Подключение не подтверждено" => "Connection not confirmed".into(),
        "Подключение отклонено" => "Connection declined".into(),
        "Подключение отменено" => "Connection canceled".into(),
        "Подпись пакета повреждена" => "Package signature is damaged".into(),
        "Подпись разработчика изменилась. Установка отменена." => {
            "The developer signature has changed. Installation canceled.".into()
        }
        "Порядок кадров" => "Frame order".into(),
        "Приложение ещё открыто" => "The app is still open".into(),
        "Приложение запущено, но доступного окна пока нет. Проверь «Экраны»." => {
            "The app is running without a visible window. Check Screens.".into()
        }
        "Приложение исчезло. Обнови каталог." => {
            "App no longer available. Refresh the library.".into()
        }
        "Приложение не установлено" => "App not installed".into(),
        "Приложение недоступно для аудио" => {
            "App audio is unavailable".into()
        }
        "Приложение ограничивает размер этого окна" => {
            "The app limits this window’s size".into()
        }
        "Приложение отклонило запрос на выход" => {
            "The app declined the quit request".into()
        }
        "Пример передачи" => "Sample transfer".into(),
        "Проверка уже идёт" => "A check is already in progress".into(),
        "Проверь доступ к ключу устройства" => {
            "Check access to the device key".into()
        }
        "Проверь доступ к локальной сети" => {
            "Check Local Network access".into()
        }
        "Проверь имя и размер файла" => "Check the file name and size".into(),
        "Путь" => "Path".into(),
        "Размер видео вне диапазона" => "Video size out of range".into(),
        "Размер кадра изменился" => "Frame size changed".into(),
        "Размер рукопожатия" => "Handshake size".into(),
        "Разреши запись" => "Allow recording".into(),
        "Разреши запись экрана для Myness Bridge" => {
            "Allow Screen Recording for Myness Bridge".into()
        }
        "Режим реального времени" => "Real-time mode".into(),
        "Релиз не подписан доверенным ключом" => {
            "Release not signed with a trusted key".into()
        }
        "Релиз отклонён" => "Release rejected".into(),
        "Связь прервалась" => "Connection lost".into(),
        "Сеанс завершён" => "Session ended".into(),
        "Сеанс недоступен" => "Session unavailable".into(),
        "Сеть изменилась" => "Network changed".into(),
        "Скопируй текст, изображение до 6 МБ или один файл" => {
            "Copy text, an image up to 6 MB, or a single file".into()
        }
        "Скопируй файл ещё раз" => "Copy the file again".into(),
        "Слишком большой манифест" => "Manifest too large".into(),
        "Слишком большой пакет" => "Packet too large".into(),
        "Служебная папка недоступна" => {
            "Application folder unavailable".into()
        }
        "Сначала подключи" => "Pair first".into(),
        "Сначала подключи этот Мак" => "Pair this Mac first".into(),
        "Сначала скопируй файл" => "Copy a file first".into(),
        "Сопряжение закрыто" => "Pairing closed".into(),
        "Срок подтверждения истёк" => "Confirmation expired".into(),
        "Текст больше 1 МБ" => "Text exceeds 1 MB".into(),
        "Тест доступен только для своего окна" => {
            "The test can capture only its own window".into()
        }
        "Удалённое окно закрыто" => "Remote window closed".into(),
        "Управление недоступно" => "Control unavailable".into(),
        "Окно изменилось. Выбери приложение ещё раз." => {
            "The window changed. Select the app again.".into()
        }
        "Для выхода без видимого окна нужен Bridge 2.1.2." => {
            "Quitting without a visible window requires Bridge 2.1.2.".into()
        }
        "Приложение ещё работает. Проверь, нужно ли сохранить документ или подтвердить выход." => {
            "The app is still running. Check for a save or quit prompt.".into()
        }
        "Не удалось проверить выход. Проверь состояние приложения на Маке." => {
            "Couldn’t verify the app quit. Check the Mac.".into()
        }
        "Открыто несколько копий. Выбери окно нужного приложения." => {
            "Multiple copies are running. Select the window you want.".into()
        }
        "Установлен отдельный модуль совместимости. Обнови комплект целиком." => {
            "A separate compatibility module is installed. Update the whole package.".into()
        }
        "Устройство не подтверждено" => "Device not approved".into(),
        "Файл не запрошен" => "File not requested".into(),
        "Файл не подтверждён" => "File not confirmed".into(),
        "Файл не получен" => "File not received".into(),
        "Формат видео" => "Video format".into(),
        "Экран" => "Screen".into(),
        "Это окно нельзя закрыть через Универсальный доступ" => {
            "Accessibility can’t close this window".into()
        }
        "Это системное приложение" => "This is a system app".into(),
        "Этот релиз несовместим" => "This release is incompatible".into(),
        _ => {
            for (prefix, text) in [
                ("macOS не разрешила захват · ", "macOS denied capture"),
                (
                    "Аппаратный кодировщик недоступен · ",
                    "Hardware encoder unavailable",
                ),
                ("Не удалось создать поток · ", "Couldn’t create a stream"),
            ] {
                if let Some(code) = s.strip_prefix(prefix) {
                    return format!("{text} · {code}").into();
                }
            }
            s.into()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_language_respects_order() {
        assert_eq!(preferred(["ru-RU", "en"].into_iter()), Language::Russian);
        assert_eq!(preferred(["EN_us", "ru"].into_iter()), Language::English);
        assert_eq!(preferred(["fr", "ru_KZ"].into_iter()), Language::Russian);
        assert_eq!(preferred(["zh"].into_iter()), Language::English);
    }
}
