//! Página real de busca do Pelando (/busca/airfryer), salva em 2026-12-04.

use promo_core::Centavos;
use promo_fontes::pelando::ler_busca;

const AIRFRYER: &str = include_str!("fixtures/pelando/busca_airfryer.html");

#[test]
fn le_os_cards_da_busca() {
    let ofertas = ler_busca(AIRFRYER);
    assert_eq!(ofertas.len(), 20, "a página diz data-result-count=20");
    let a = &ofertas[0];
    assert_eq!(a.titulo, "Air Fryer Dako Inox 1700W Touch 8 Funções");
    assert_eq!(a.id, "ad982a24-14cb-4c5f-850b-61529ca573af");
    assert_eq!(a.url, "https://www.pelando.com.br/d/air-fryer-dako-inox-1700w-touch-8-funcoes-6942");
    assert_eq!(a.preco, Some(Centavos(22700)));
    assert_eq!(a.loja.as_deref(), Some("Mercado Livre"));
    assert_eq!(a.idade_min, Some(55));
    assert!(a.ativa);
    // ids únicos e todo card com título
    let ids: std::collections::HashSet<_> = ofertas.iter().map(|o| &o.id).collect();
    assert_eq!(ids.len(), ofertas.len());
    assert!(ofertas.iter().all(|o| !o.titulo.is_empty()));
    // a maioria tem preço legível
    assert!(ofertas.iter().filter(|o| o.preco.is_some()).count() >= 15);
}

#[test]
fn resumo_da_fixture() {
    for o in ler_busca(AIRFRYER) {
        eprintln!("{:>12} | {:<14} | {:>6?} | {}", o.selo, o.loja.unwrap_or_default(), o.idade_min, o.titulo);
    }
}
