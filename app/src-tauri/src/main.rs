//! Promo: monitor pessoal de promoções na bandeja do Windows.
//! Fecha para a bandeja; avisa com um pop-up próprio no canto da tela quando um monitor bate.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod atualizacao;
mod comandos;
mod contador;
mod discord;
mod popup;
mod vigia;

use promo_store::Store;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent, Wry};

pub const BANDEJA: &str = "principal";
/// Argumento passado pelo início automático com o Windows: sobe só na bandeja.
const ARG_MINIMIZADO: &str = "--minimizado";

pub struct Estado {
    pub store: Mutex<Store>,
    pub vigia: vigia::Controle,
    pub banco: PathBuf,
}

struct ItemPausa(CheckMenuItem<Wry>);

pub fn mostrar(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    contador::sobrepor(app);
}

pub fn sincronizar_pausa(app: &AppHandle, pausado: bool) {
    if let Some(item) = app.try_state::<ItemPausa>() {
        let _ = item.0.set_checked(pausado);
    }
}

fn pausar_pela_bandeja(app: &AppHandle, pausado: bool) {
    let estado = app.state::<Estado>();
    if let Ok(s) = estado.store.lock() {
        let _ = s.definir_config("pausado", if pausado { "1" } else { "0" });
    }
    estado.vigia.enviar(vigia::Ordem::Recarregar);
}

fn criar_bandeja(app: &AppHandle, pausado: bool) -> tauri::Result<CheckMenuItem<Wry>> {
    let abrir = MenuItem::with_id(app, "abrir", "Abrir", true, None::<&str>)?;
    let escanear = MenuItem::with_id(app, "escanear", "Escanear agora", true, None::<&str>)?;
    let pausar = CheckMenuItem::with_id(app, "pausar", "Pausar monitoramento", true, pausado, None::<&str>)?;
    let sair = MenuItem::with_id(app, "sair", "Sair", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&abrir, &escanear, &pausar, &sep, &sair])?;
    let item_pausa = pausar.clone();
    TrayIconBuilder::with_id(BANDEJA)
        .icon(app.default_window_icon().cloned().expect("ícone padrão do app"))
        .tooltip("Promo — monitorando")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "abrir" => mostrar(app),
            "escanear" => app.state::<Estado>().vigia.enviar(vigia::Ordem::Agora),
            "pausar" => pausar_pela_bandeja(app, item_pausa.is_checked().unwrap_or(false)),
            "sair" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|t, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                mostrar(t.app_handle());
            }
        })
        .build(app)?;
    Ok(pausar)
}

fn main() {
    let banco = promo_store::caminho_padrao();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| mostrar(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![ARG_MINIMIZADO]),
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            app.manage(popup::FilaPopup::default());
            app.manage(atualizacao::Atualizacao::default());
            let store = Store::abrir(&banco)?;
            store.semear_canais_iniciais()?;
            let pausado = vigia::pausado(&store);
            let nao_lidos = store.nao_vistos().unwrap_or(0);
            let controle = vigia::iniciar(app.handle().clone(), banco.clone())?;
            app.manage(Estado { store: Mutex::new(store), vigia: controle, banco: banco.clone() });
            let item = criar_bandeja(app.handle(), pausado)?;
            app.manage(ItemPausa(item));
            contador::mostrar(app.handle(), nao_lidos);
            atualizacao::iniciar(app.handle().clone());
            if !std::env::args().any(|a| a == ARG_MINIMIZADO) {
                mostrar(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            // Fechar a janela só esconde: o monitoramento continua na bandeja.
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            comandos::listar_monitores,
            comandos::salvar_monitor,
            comandos::ativar_monitor,
            comandos::remover_monitor,
            comandos::lojas,
            comandos::pesquisar_preco,
            comandos::aplicar_pesquisa,
            comandos::pesquisas,
            comandos::ia_status,
            comandos::ia_conectar,
            comandos::ia_definir_ativa,
            comandos::listar_canais,
            comandos::adicionar_canal,
            comandos::ativar_canal,
            comandos::remover_canal,
            comandos::alertas,
            comandos::historico_precos,
            comandos::marcar_vistos,
            comandos::marcar_visto,
            comandos::abrir_link,
            comandos::status,
            comandos::escanear_agora,
            comandos::definir_pausa,
            comandos::definir_intervalo,
            comandos::definir_inicio_windows,
            comandos::definir_som,
            comandos::definir_busca_lojas,
            comandos::previa_busca,
            comandos::buscas_dos_monitores,
            comandos::testar_alerta,
            comandos::conteudo_popup,
            comandos::posicionar_popup,
            comandos::fechar_popup,
            comandos::mostrar_janela,
            comandos::atualizacao_status,
            comandos::verificar_atualizacao,
            comandos::instalar_atualizacao,
            comandos::discord_status,
            comandos::discord_salvar_webhook,
            comandos::discord_definir_ativo,
            comandos::discord_testar,
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o app");
}
