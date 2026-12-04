//! Páginas reais de t.me/s/<canal> salvas em 2026-12-04 (tests/fixtures/telegram).

use promo_core::Analise;
use promo_fontes::ler_previa;

fn fixture(nome: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/telegram/{nome}.html", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn le_todos_os_canais_salvos() {
    for (nome, canal_pagina) in [
        ("focandoeletro", "focandoeletro"),
        ("ofertasthautec", "ofertasthautec"),
        ("cuponomia", "cuponsoferta"),
        ("pechinchou", "pechinchou"),
    ] {
        let posts = ler_previa(&fixture(nome));
        assert!(posts.len() >= 15, "{nome}: só {} posts", posts.len());
        assert!(posts.windows(2).all(|w| w[0].num < w[1].num), "{nome}: fora de ordem");
        for p in &posts {
            assert_eq!(p.canal_pagina, canal_pagina);
            assert!(p.data.is_some(), "{}: sem data", p.url);
            assert!(!p.texto.contains('<') && !p.texto.contains("&#"), "{}: HTML no texto", p.url);
            assert!(p.links.iter().all(|l| !l.contains("t.me/")), "{}: link do Telegram", p.url);
            let _ = Analise::de(&p.texto, &p.links); // não pode entrar em pânico com texto real
        }
    }
}

#[test]
fn imprime_resumo() {
    for nome in ["focandoeletro", "ofertasthautec", "cuponomia", "pechinchou"] {
        for p in ler_previa(&fixture(nome)) {
            let a = Analise::de(&p.texto, &p.links);
            println!(
                "{} | {:?} | preço {:?} antigo {:?} | cupom {:?} off {:?} {:?}% | loja {:?}\n    {}",
                p.url, a.titulo, a.precos.preco.map(|c| c.to_string()), a.precos.antigo.map(|c| c.to_string()),
                a.cupom.codigos, a.cupom.off_reais.map(|c| c.to_string()), a.cupom.off_pct, a.loja,
                p.texto.replace('\n', " / ").chars().take(220).collect::<String>()
            );
        }
    }
}

fn post(nome: &str, num: i64) -> promo_fontes::PostTelegram {
    ler_previa(&fixture(nome)).into_iter().find(|p| p.num == num).unwrap()
}

#[test]
fn analise_de_posts_reais() {
    let p = post("focandoeletro", 14903);
    assert_eq!(Analise::de(&p.texto, &p.links).cupom.codigos, ["MELIQJ", "6OMELI", "WJMELI", "PROMOTECHCASA"]);

    let p = post("cuponomia", 13023);
    let a = Analise::de(&p.texto, &p.links);
    for c in ["MELIMAIS274G", "MELIQDA", "MELIY02", "MELI464", "MELI5GN"] {
        assert!(a.cupom.codigos.iter().any(|x| x == c), "faltou {c}: {:?}", a.cupom.codigos);
    }
    assert_eq!(a.precos.preco, None);

    let p = post("focandoeletro", 14892);
    let a = Analise::de(&p.texto, &p.links);
    assert!(a.titulo.starts_with("Forno Elétrico Philco 50L"));
    assert_eq!(a.precos.preco.map(|c| c.0), Some(35615));
    assert_eq!(a.precos.antigo.map(|c| c.0), Some(52900));
    assert_eq!(a.cupom.codigos, ["1XMELI"]);

    let p = post("pechinchou", 244034);
    let a = Analise::de(&p.texto, &p.links);
    assert_eq!((a.precos.preco.map(|c| c.0), a.precos.antigo), (Some(231100), None));
}
