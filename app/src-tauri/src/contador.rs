//! Número de alertas não lidos: bolinha vermelha sobre o ícone da barra de tarefas
//! (ícone de sobreposição do Windows) e sobre o ícone da bandeja, mais a dica da bandeja.
//! O número é desenhado aqui mesmo com uma fonte de pixels 3x5, sem dependência nova.

use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::image::Image;
use tauri::{AppHandle, Manager};

/// Último total aplicado: reaplicado quando a janela volta a aparecer (esconder a janela
/// tira o botão da barra de tarefas e, com ele, a sobreposição).
static ATUAL: AtomicUsize = AtomicUsize::new(0);

const VERMELHO: [u8; 3] = [0xd9, 0x2d, 0x20];
const BRANCO: [u8; 3] = [0xff, 0xff, 0xff];

/// Glifos 3x5, uma linha por byte (bit 2 = coluna da esquerda).
fn glifo(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 1, 1],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        _ => [0, 2, 7, 2, 0], // '+'
    }
}

/// Texto da bolinha: até 9, depois "9+".
pub fn texto(n: usize) -> String {
    if n > 9 { "9+".into() } else { n.to_string() }
}

/// Bolinha `d`×`d` em RGBA com o número centralizado (borda suavizada).
pub fn bolinha(n: usize, d: u32) -> Vec<u8> {
    let txt: Vec<char> = texto(n).chars().collect();
    let colunas = txt.len() as u32 * 4 - 1;
    let df = d as f32;
    let escala = ((0.8 * df / colunas as f32).min(0.62 * df / 5.0) as u32).max(1);
    let (lt, at) = (colunas * escala, 5 * escala);
    let (x0, y0) = ((d.saturating_sub(lt)) / 2, (d.saturating_sub(at)).div_ceil(2));
    let raio = df / 2.0;
    let mut px = vec![0u8; (d * d * 4) as usize];
    for y in 0..d {
        for x in 0..d {
            // cobertura do círculo por 4x4 subamostras
            let mut dentro = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = x as f32 + (sx as f32 + 0.5) / 4.0 - raio;
                    let fy = y as f32 + (sy as f32 + 0.5) / 4.0 - raio;
                    if fx * fx + fy * fy <= raio * raio {
                        dentro += 1;
                    }
                }
            }
            if dentro == 0 {
                continue;
            }
            let letra = x >= x0 && y >= y0 && x < x0 + lt && y < y0 + at && {
                let (cx, cy) = ((x - x0) / escala, (y - y0) / escala);
                let (i, col) = ((cx / 4) as usize, cx % 4);
                col < 3 && glifo(txt[i])[cy as usize] & (4 >> col) != 0
            };
            let cor = if letra { BRANCO } else { VERMELHO };
            let i = ((y * d + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&cor);
            px[i + 3] = (dentro * 255 / 16) as u8;
        }
    }
    px
}

/// Cola a bolinha no canto inferior direito de uma cópia do ícone (RGBA `l`×`a`).
pub fn com_bolinha(icone: &[u8], l: u32, a: u32, n: usize) -> Vec<u8> {
    let mut out = icone.to_vec();
    let d = (l.min(a) as f32 * 0.62).round() as u32;
    let b = bolinha(n, d);
    let (ox, oy) = (l - d, a - d);
    for y in 0..d {
        for x in 0..d {
            let s = ((y * d + x) * 4) as usize;
            let alfa = b[s + 3] as u32;
            if alfa == 0 {
                continue;
            }
            let t = (((oy + y) * l + ox + x) * 4) as usize;
            for c in 0..3 {
                out[t + c] = ((b[s + c] as u32 * alfa + out[t + c] as u32 * (255 - alfa)) / 255) as u8;
            }
            out[t + 3] = out[t + 3].max(alfa as u8);
        }
    }
    out
}

/// Aplica o total de não lidos no ícone da barra de tarefas, na bandeja e na dica.
pub fn mostrar(app: &AppHandle, n: usize) {
    ATUAL.store(n, Ordering::Relaxed);
    if let Some(t) = app.tray_by_id(crate::BANDEJA) {
        let dica = match n {
            0 => "Promo — monitorando".to_string(),
            1 => "Promo — 1 alerta não lido".to_string(),
            n => format!("Promo — {n} alertas não lidos"),
        };
        let _ = t.set_tooltip(Some(dica));
        if let Some(ic) = app.default_window_icon() {
            let (l, a) = (ic.width(), ic.height());
            let rgba = if n == 0 { ic.rgba().to_vec() } else { com_bolinha(ic.rgba(), l, a, n) };
            let _ = t.set_icon(Some(Image::new_owned(rgba, l, a)));
        }
    }
    sobrepor(app);
}

/// Reaplica a sobreposição da barra de tarefas (chamar depois de mostrar a janela).
pub fn sobrepor(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else { return };
    let n = ATUAL.load(Ordering::Relaxed);
    if n == 0 {
        let _ = w.set_overlay_icon(None);
        return;
    }
    // a sobreposição tem 16x16 lógicos: desenha no tamanho físico para não borrar
    let d = (16.0 * w.scale_factor().unwrap_or(1.0)).round() as u32;
    let _ = w.set_overlay_icon(Some(Image::new_owned(bolinha(n, d), d, d)));
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pixel(px: &[u8], d: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * d + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn texto_para_em_nove_mais() {
        assert_eq!(texto(1), "1");
        assert_eq!(texto(9), "9");
        assert_eq!(texto(10), "9+");
        assert_eq!(texto(250), "9+");
    }

    #[test]
    fn bolinha_redonda_com_numero_branco() {
        for d in [16, 20, 24, 32] {
            for n in [1, 7, 42] {
                let b = bolinha(n, d);
                assert_eq!(b.len(), (d * d * 4) as usize);
                assert_eq!(pixel(&b, d, 0, 0)[3], 0, "canto transparente (d={d})");
                let brancos = b.chunks(4).filter(|p| p[..3] == BRANCO && p[3] > 0).count();
                let vermelhos = b.chunks(4).filter(|p| p[..3] == VERMELHO && p[3] == 255).count();
                assert!(brancos >= 5, "número visível (d={d}, n={n})");
                assert!(vermelhos > brancos, "fundo vermelho domina (d={d}, n={n})");
            }
        }
    }

    #[test]
    fn um_desenha_o_glifo_certo() {
        // d=16: escala 3 → glifo 9x15; o "1" tem a coluna do meio inteira acesa
        let d = 16;
        let b = bolinha(1, d);
        let brancos: Vec<(u32, u32)> = (0..d)
            .flat_map(|y| (0..d).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&b, d, x, y)[..3] == BRANCO && pixel(&b, d, x, y)[3] > 0)
            .collect();
        let xs: Vec<u32> = brancos.iter().map(|p| p.0).collect();
        let ys: Vec<u32> = brancos.iter().map(|p| p.1).collect();
        let (minx, maxx) = (*xs.iter().min().unwrap(), *xs.iter().max().unwrap());
        let (miny, maxy) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
        assert!(maxx - minx < maxy - miny, "mais alto que largo");
        assert!((minx + maxx) as i32 - (d as i32 - 1) <= 2, "centralizado na horizontal");
    }

    #[test]
    fn colar_no_icone_so_mexe_no_canto() {
        let (l, a) = (32, 32);
        let icone = vec![10u8; (l * a * 4) as usize];
        let out = com_bolinha(&icone, l, a, 3);
        assert_eq!(pixel(&out, l, 0, 0), [10, 10, 10, 10], "canto oposto intacto");
        assert_ne!(pixel(&out, l, 25, 25), [10, 10, 10, 10], "canto inferior direito pintado");
    }
}
