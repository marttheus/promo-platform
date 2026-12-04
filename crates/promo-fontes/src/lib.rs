//! Fontes de ofertas. Cada uma converte HTML/JSON de fora em tipos válidos ou erro explícito.

pub mod http;
pub mod pelando;
pub mod telegram;

pub use http::{Cliente, ErroHttp};
pub use telegram::{Canal, PostTelegram, ler_canal, ler_previa};
pub use pelando::OfertaPelando;
