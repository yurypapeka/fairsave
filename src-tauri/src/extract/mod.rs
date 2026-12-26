//! Извлечение метаданных и классификация отказов по настоящим строкам yt-dlp.
//!
//! player_client руками не выбираем: список клиентов у yt-dlp меняется, зашитое
//! предположение — будущий тикет. Работа начинается там, где yt-dlp уже сдался.

mod classify;
mod detail;
mod failure;
mod media;
mod probe;
mod sponsorblock;
mod stem;

pub use detail::*;
pub use failure::*;
pub use media::*;
pub use probe::*;
pub use sponsorblock::*;
pub use stem::*;
