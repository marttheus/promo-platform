//! Domínio do promo-platform: puro, sem I/O. As fronteiras (HTML, banco, rede) convertem
//! para estes tipos ou devolvem erro; daqui pra dentro nada é revalidado.

pub mod analise;
pub mod cupom;
pub mod dinheiro;
pub mod loja;
pub mod monitor;
pub mod pesquisa;
pub mod preco;
pub mod termometro;
pub mod termos;
pub mod texto;
pub mod titulo;

pub use analise::Analise;
pub use dinheiro::Centavos;
pub use loja::Loja;
pub use monitor::{Disparo, Monitor, MonitorCfg, TipoMonitor};
pub use pesquisa::{Confianca, Fonte, PesquisaBruta, PesquisaPreco, TermosSugeridos};
pub use termometro::{Nivel, Termometro};
