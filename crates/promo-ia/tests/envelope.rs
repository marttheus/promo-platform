//! Saídas do `claude -p --output-format json`. `erro_login_expirado.json` e
//! `real_barra_domyos.json` são reais (capturadas em 2026-12-04, sonnet);
//! `sintetico_*` foi escrita à mão no mesmo formato.

use promo_core::{Centavos, pesquisa::Confianca};
use promo_ia::{ErroIa, Executor, ler_envelope, pesquisar_preco};

const LOGIN_EXPIRADO: &str = include_str!("fixtures/erro_login_expirado.json");
const SUCESSO: &str = include_str!("fixtures/sintetico_sucesso.json");
const REAL: &str = include_str!("fixtures/real_barra_domyos.json");

struct Gravado(&'static str);
impl Executor for Gravado {
    fn executar(&self, prompt: &str, schema: &str) -> Result<String, ErroIa> {
        assert!(prompt.contains("Produto: Barra de porta Domyos"));
        assert!(schema.contains("termometro"));
        Ok(self.0.to_string())
    }
}

#[test]
fn login_expirado_vira_erro_claro() {
    assert!(matches!(ler_envelope(LOGIN_EXPIRADO), Err(ErroIa::NaoLogado)));
    let e = pesquisar_preco(&Gravado(LOGIN_EXPIRADO), "Barra de porta Domyos", "").unwrap_err();
    assert!(e.to_string().contains("/login"));
}

#[test]
fn sucesso_vira_pesquisa_validada() {
    let r = pesquisar_preco(&Gravado(SUCESSO), "Barra de porta Domyos", "").unwrap();
    assert_eq!(r.pesquisa.preco_max, Centavos(29900));
    let t = r.pesquisa.termometro.unwrap();
    assert_eq!((t.pelando, t.quente, t.morno), (Centavos(22990), Centavos(25500), Centavos(28000)));
    assert_eq!(r.pesquisa.confianca, Confianca::Media);
    assert_eq!(r.pesquisa.fontes[0].url, "https://www.zoom.com.br/barra");
    assert_eq!(r.custo_usd, Some(0.21));
}

#[test]
fn json_no_texto_com_cerca_tambem_serve() {
    let texto = "Aqui está:\n```json\n{\"produto\":\"X\",\"menor_preco_visto\":null,\"preco_tipico\":10,\"confianca\":\"baixa\",\"justificativa\":\"pouca coisa\",\"fontes\":[{\"url\":\"https://pelando.com.br/a\",\"descricao\":\"\",\"preco\":null,\"quando\":null}]}\n```";
    let env = serde_json::json!({"type":"result","subtype":"success","is_error":false,"result":texto}).to_string();
    let (v, _) = ler_envelope(&env).unwrap();
    assert_eq!(v["preco_tipico"], 10);
}

#[test]
fn resposta_sem_fonte_nao_passa() {
    let env = SUCESSO.replace("https://www.zoom.com.br/barra", "nada");
    let e = pesquisar_preco(&Gravado(Box::leak(env.into_boxed_str())), "Barra de porta Domyos", "").unwrap_err();
    assert!(e.to_string().contains("fonte"));
}

#[test]
fn lixo_vira_erro_de_formato() {
    assert!(matches!(ler_envelope("não é json"), Err(ErroIa::Formato(_))));
}

#[test]
fn resposta_real_do_sonnet_passa_pela_validacao() {
    let r = pesquisar_preco(&Gravado(REAL), "Barra de porta Domyos", "").unwrap();
    let p = &r.pesquisa;
    // Capturada antes do termômetro: sem as faixas da IA, o app calcula.
    let t = p.termometro.unwrap();
    assert_eq!((t.pelando, t.quente, t.morno), (Centavos(26999), Centavos(27999), Centavos(28999)));
    assert_eq!(p.preco_max, Centavos(29999));
    assert_eq!(p.menor_visto, Some(Centavos(26999)));
    assert_eq!(p.preco_tipico, Some(Centavos(29999)));
    assert_eq!(p.confianca, Confianca::Baixa);
    assert_eq!(p.fontes.len(), 3);
    assert!(p.fontes.iter().all(|f| f.url.starts_with("https://www.decathlon.com.br/")));
    // o menor visto tem fonte: nada foi descartado
    assert!(!p.justificativa.contains("sem fonte"));
    assert!(r.custo_usd.is_some_and(|c| c > 0.0));
}
