//! Treat a lost socket as a lost socket, never as proof the remote application
//! quit. Automatic attempts always Watch the original bundle + PID + CGWindowID.
//! Only explicit Open again is allowed to send Launch.
use crate::*;
pub fn retry_delay(attempt: u8) -> u64 {
    [
        380_000, 900_000, 1_900_000, 4_000_000, 8_000_000, 15_000_000,
    ][attempt.min(5) as usize]
}
pub fn permanent(message: &str) -> bool {
    control::gone(message)
        || [
            "Управление недоступно",
            "На Маке не разрешена",
            "Разреши запись",
            "Сначала подключи",
            "Обнови Myness",
            "Проверь доступ к локальной сети",
            "Неверный ключ",
            "Устройство не подтверждено",
        ]
        .iter()
        .any(|s| message.starts_with(s))
}
impl Viewer {
    pub fn ended(&mut self, reason: &str) {
        self.stream.link.disconnect();
        self.stream.link.token = 0;
        self.stream.link.online = false;
        self.stream.sound = false;
        self.stream.ready = false;
        self.stream.shelved = false;
        self.stream.checking = false;
        self.activation.cancel();
        self.stream.copy_until = 0;
        self.stream.transfer = None;
        self.stream.keys = false;
        self.stream.buttons = 0;
        self.closing = 0;
        if permanent(reason) {
            self.stream.reason = reason.into();
            self.retry_at = 0;
        } else {
            self.stream.reason = "Восстанавливаю связь".into();
            self.retry_at = now_us() + retry_delay(self.retry);
        }
        self.show_bar = true;
        self.last_move = now_us();
        self.stage.dirty()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_end_does_not_close_or_relaunch_a_window() {
        for s in [
            "",
            "Связь прервалась",
            "Захват остановлен",
            "Мак не ответил вовремя",
            "Окно не отдаёт кадры",
        ] {
            assert!(!permanent(s))
        }
        assert!(permanent("Окно закрыто. Обнови список."));
        assert!(permanent("Окно уже закрыто или скрыто"));
        assert!(permanent("Удалённое окно закрыто"));
        assert!(retry_delay(0) < 500_000);
        assert_eq!(retry_delay(255), 15_000_000);
    }
}
