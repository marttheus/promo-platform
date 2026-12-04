//! Posts reais que já deram alerta errado.

use promo_core::{Analise, Centavos, Loja, Monitor, MonitorCfg, TipoMonitor};

const TOALHA: &str = "CORRE QUE ESSE JOGO DE TOALHAS KARSTEN TÁ MUITO BOM\n🤩 Jogo de Toalhas Karsten Bosco 4 Peças\n\n😵 De: R$ 169\n🤑 Por: R$ 71 no Pix\n🎟️ CUPOM: Aplique o Cupom de 30% OFF no Anúncio (logo abaixo do preço) + Selecione Pix\n\n🛒 Compre aqui: https://meli.la/1xi2dri\n\nLoja Oficial no ML";

#[test]
fn cupom_no_anuncio_de_produto_nao_dispara_monitor_de_cupom() {
    let links = vec!["https://meli.la/1xi2dri".to_string()];
    let a = Analise::de(TOALHA, &links);
    assert_eq!(a.precos.preco, Some(Centavos(7100)));
    assert_eq!(a.precos.antigo, Some(Centavos(16900)));
    let m = Monitor::novo(MonitorCfg {
        id: 1,
        nome: "Cupons ML".into(),
        tipo: TipoMonitor::Cupom,
        lojas: vec![Loja::MercadoLivre],
        cupom_min_pct: Some(15),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(m.avaliar(TOALHA, &a), None);
}
