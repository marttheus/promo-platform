//! Atualização automática: consulta o `latest.json` da última release no GitHub (assinado com a
//! chave do projeto) logo depois de abrir e a cada 6 h. Só avisa; instalar é sempre um clique.

use crate::BANDEJA;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

const PRIMEIRA: Duration = Duration::from_secs(20);
const INTERVALO: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Serialize)]
pub struct Disponivel {
    pub versao: String,
    pub notas: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AtualizacaoView {
    pub atual: String,
    pub disponivel: Option<Disponivel>,
}

#[derive(Default)]
pub struct Atualizacao(Mutex<Option<Disponivel>>);

pub fn view(app: &AppHandle) -> AtualizacaoView {
    AtualizacaoView {
        atual: app.package_info().version.to_string(),
        disponivel: app.state::<Atualizacao>().0.lock().ok().and_then(|d| d.clone()),
    }
}

/// Verifica em segundo plano. Em build de desenvolvimento não verifica sozinho.
pub fn iniciar(app: AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(PRIMEIRA);
        loop {
            let _ = tauri::async_runtime::block_on(verificar(&app));
            std::thread::sleep(INTERVALO);
        }
    });
}

pub async fn verificar(app: &AppHandle) -> Result<AtualizacaoView, String> {
    let achada = app.updater().map_err(txt)?.check().await.map_err(txt)?;
    let nova = achada.map(|u| Disponivel { versao: u.version, notas: u.body.filter(|b| !b.trim().is_empty()) });
    let mudou = {
        let estado = app.state::<Atualizacao>();
        let mut atual = estado.0.lock().map_err(|_| "estado indisponível")?;
        let mudou = atual.as_ref().map(|d| &d.versao) != nova.as_ref().map(|d| &d.versao);
        atual.clone_from(&nova);
        mudou
    };
    if mudou
        && let Some(d) = &nova
        && let Some(t) = app.tray_by_id(BANDEJA)
    {
        let _ = t.set_tooltip(Some(format!("Promo — versão {} disponível", d.versao)));
    }
    let v = view(app);
    let _ = app.emit("atualizacao", &v);
    Ok(v)
}

/// Baixa, confere a assinatura e roda o instalador (modo passivo: só a barra de progresso).
/// No Windows o instalador fecha o app e abre a versão nova.
pub async fn instalar(app: &AppHandle) -> Result<(), String> {
    let Some(update) = app.updater().map_err(txt)?.check().await.map_err(txt)? else {
        return Err("já está na versão mais recente".into());
    };
    let mut baixado = 0usize;
    let progresso = app.clone();
    update
        .download_and_install(
            move |pedaco, total| {
                baixado += pedaco;
                let pct = total.filter(|t| *t > 0).map(|t| (baixado as u64 * 100 / t).min(100));
                let _ = progresso.emit("atualizacao-progresso", pct);
            },
            || {},
        )
        .await
        .map_err(txt)?;
    app.restart();
}

fn txt(e: impl std::fmt::Display) -> String {
    e.to_string()
}
