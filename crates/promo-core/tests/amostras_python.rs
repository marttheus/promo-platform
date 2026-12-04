//! Compara a análise de cupom com o que o `tg_scan.py` gravou em `spec/amostras/telegram.jsonl`.
//! Diferenças esperadas (bugs do Python) ficam listadas aqui, uma a uma.

use promo_core::Analise;
use serde_json::Value;

const AMOSTRAS: &str = include_str!("../../../spec/amostras/telegram.jsonl");

/// post_url -> códigos corretos quando o Python errou.
const CORRECOES: &[(&str, &[&str])] = &[
    // "60W AVTE01" é o modelo do ventilador, não um código
    ("https://t.me/pechinchou/241455", &[]),
];

#[test]
fn cupons_batem_com_o_python_exceto_bugs_conhecidos() {
    let mut divergencias = Vec::new();
    for linha in AMOSTRAS.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(linha).expect("jsonl válido");
        let url = v["post_url"].as_str().unwrap();
        let texto = v["texto"].as_str().unwrap();
        let links: Vec<String> = v["links"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
        let a = Analise::de(texto, &links);
        assert!(a.cupom.eh_cupom(), "{url}: o Python viu cupom e nós não");

        let esperado: Vec<String> = match CORRECOES.iter().find(|(u, _)| *u == url) {
            Some((_, c)) => c.iter().map(|s| s.to_string()).collect(),
            None => v["codigos"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect(),
        };
        if a.cupom.codigos != esperado {
            divergencias.push(format!("{url}: nós {:?} x esperado {esperado:?}", a.cupom.codigos));
        }
        let off_py = v["off_reais"].as_f64().unwrap();
        let off_rs = a.cupom.off_reais.map(|c| c.reais_f64()).unwrap_or(0.0);
        if (off_py - off_rs).abs() > 0.001 {
            divergencias.push(format!("{url}: off_reais nós {off_rs} x python {off_py}"));
        }
    }
    assert!(divergencias.is_empty(), "divergências:\n{}", divergencias.join("\n"));
}
