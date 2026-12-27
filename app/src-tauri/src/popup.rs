//! Pop-up próprio no canto inferior direito (não usa a central de notificações do Windows)
//! e o "plim" tocado pelo próprio app. Funciona mesmo com as notificações do Windows
//! desligadas.

use promo_core::Nivel;
use promo_motor::Achado;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

pub const ROTULO: &str = "alerta";
pub const LARGURA: f64 = 380.0;
const MARGEM: f64 = 14.0;
/// Cards mostrados de uma vez; o resto vira "e mais N".
pub const MAX_CARDS: usize = 3;

pub const SEM_SOM: &str = "nenhum";
pub const SONS: [(&str, &[u8]); 2] =
    [("plim", include_bytes!("../sons/plim.wav")), ("sino", include_bytes!("../sons/sino.wav"))];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemPopup {
    /// Alerta gravado (para marcar como lido ao abrir); `None` no alerta de teste.
    pub id: Option<i64>,
    pub titulo: String,
    pub preco: Option<String>,
    pub nivel: Option<Nivel>,
    pub detalhe: String,
    pub link: String,
    /// Condições do cupom (as primeiras; a lista inteira fica na janela).
    #[serde(default)]
    pub condicoes: Vec<String>,
    /// "Publicado há 14 h, enquanto o app estava fechado".
    #[serde(default)]
    pub aviso: Option<String>,
}

/// Condições mostradas no pop-up; o resto fica na janela.
pub const MAX_CONDICOES: usize = 3;

/// "35 min", "14 h", "3 dias"
pub fn duracao(d: chrono::Duration) -> String {
    let m = d.num_minutes().max(0);
    if m < 60 {
        format!("{m} min")
    } else if m < 48 * 60 {
        format!("{} h", m / 60)
    } else {
        format!("{} dias", m / 1440)
    }
}

/// O que o pop-up mostra: até [`MAX_CARDS`] alertas e quantos ficaram de fora.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ConteudoPopup {
    pub itens: Vec<ItemPopup>,
    pub mais: usize,
}

/// Fila do pop-up: alertas que chegam com ele aberto entram no topo.
#[derive(Default)]
pub struct FilaPopup(pub Mutex<ConteudoPopup>);

pub fn item_de(a: &Achado, agora: chrono::DateTime<chrono::Utc>) -> ItemPopup {
    let d = &a.disparo;
    let loja = d.loja.map(|l| format!(" · {}", l.nome())).unwrap_or_default();
    let aviso = a
        .publicado_em
        .filter(|_| a.recuperado(agora))
        .map(|p| format!("Publicado há {}, enquanto o app estava fechado", duracao(agora - p)));
    ItemPopup {
        id: a.alerta.as_ref().map(|al| al.id),
        titulo: d.titulo.clone(),
        preco: d.preco.map(|p| p.to_string()),
        nivel: d.nivel,
        detalhe: format!("{}{loja}", d.motivo),
        link: a.link.clone(),
        condicoes: d.condicoes.iter().take(MAX_CONDICOES).cloned().collect(),
        aviso,
    }
}

/// Junta os novos ao que já está na tela (novos primeiro) respeitando o limite de cards.
pub fn juntar(atual: &ConteudoPopup, novos: Vec<ItemPopup>) -> ConteudoPopup {
    let mut todos = novos;
    todos.extend(atual.itens.iter().cloned());
    let total = todos.len() + atual.mais;
    todos.truncate(MAX_CARDS);
    ConteudoPopup { mais: total - todos.len(), itens: todos }
}

/// Mostra (ou atualiza) o pop-up com estes alertas.
pub fn mostrar(app: &AppHandle, novos: Vec<ItemPopup>) {
    if novos.is_empty() {
        return;
    }
    let conteudo = {
        let fila = app.state::<FilaPopup>();
        let Ok(mut c) = fila.0.lock() else { return };
        *c = juntar(&c, novos);
        c.clone()
    };
    if let Some(w) = app.get_webview_window(ROTULO) {
        let _ = app.emit_to(ROTULO, "popup", &conteudo);
        let _ = w.show();
        return;
    }
    // A janela nasce escondida; a página mede a altura e chama `posicionar`, que a mostra.
    let _ = WebviewWindowBuilder::new(app, ROTULO, WebviewUrl::App("alerta.html".into()))
        .title("Promo — alerta")
        .inner_size(LARGURA, 140.0)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .shadow(true)
        .visible(false)
        .build();
}

/// Canto inferior direito da área útil (acima da barra de tarefas) do monitor principal.
pub fn posicionar(app: &AppHandle, altura: f64) -> tauri::Result<()> {
    let Some(w) = app.get_webview_window(ROTULO) else { return Ok(()) };
    let altura = altura.clamp(80.0, 720.0);
    w.set_size(LogicalSize::new(LARGURA, altura))?;
    if let Some(m) = w.primary_monitor()?.or(w.current_monitor()?) {
        let esc = m.scale_factor();
        let area = m.work_area();
        // set_position move a borda externa, que no Windows tem bordas invisíveis;
        // a conta é feita para a parte visível (interna) ficar a MARGEM do canto.
        let (fora, dentro) = (w.outer_position()?, w.inner_position()?);
        let (dx, dy) = (dentro.x - fora.x, dentro.y - fora.y);
        let x = area.position.x + area.size.width as i32 - ((LARGURA + MARGEM) * esc) as i32 - dx;
        let y = area.position.y + area.size.height as i32 - ((altura + MARGEM) * esc) as i32 - dy;
        w.set_position(PhysicalPosition::new(x, y))?;
    }
    w.show()
}

pub fn fechar(app: &AppHandle) {
    if let Ok(mut c) = app.state::<FilaPopup>().0.lock() {
        *c = ConteudoPopup::default();
    }
    if let Some(w) = app.get_webview_window(ROTULO) {
        let _ = w.hide();
    }
}

/// Toca o som escolhido sem travar quem chamou. Sem saída de áudio: silêncio, sem erro.
pub fn tocar(nome: &str) {
    let Some(&(_, wav)) = SONS.iter().find(|(n, _)| *n == nome) else { return };
    std::thread::spawn(move || {
        let Ok(saida) = rodio::DeviceSinkBuilder::open_default_sink() else { return };
        if let Ok(p) = rodio::play(saida.mixer(), std::io::Cursor::new(wav)) {
            p.sleep_until_end();
        }
    });
}

#[cfg(test)]
mod testes {
    use super::*;

    fn item(t: &str) -> ItemPopup {
        ItemPopup {
            id: None,
            titulo: t.into(),
            preco: None,
            nivel: None,
            detalhe: String::new(),
            link: String::new(),
            condicoes: Vec::new(),
            aviso: None,
        }
    }

    #[test]
    fn novos_entram_no_topo_e_o_excesso_vira_contagem() {
        let c = juntar(&ConteudoPopup::default(), vec![item("a"), item("b")]);
        assert_eq!(c.itens.len(), 2);
        assert_eq!(c.mais, 0);
        let c = juntar(&c, vec![item("c"), item("d")]);
        let titulos: Vec<_> = c.itens.iter().map(|i| i.titulo.as_str()).collect();
        assert_eq!(titulos, ["c", "d", "a"]);
        assert_eq!(c.mais, 1);
        let c = juntar(&c, vec![item("e")]);
        assert_eq!(c.itens[0].titulo, "e");
        assert_eq!(c.mais, 2);
    }

    #[test]
    fn sons_embutidos_sao_wav() {
        for (nome, wav) in SONS {
            assert_eq!(&wav[..4], b"RIFF", "{nome}");
            assert_eq!(&wav[8..12], b"WAVE", "{nome}");
        }
    }
}
