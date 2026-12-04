//! Saídas do `claude -p --output-format json`. `erro_login_expirado.json` é real
//! (capturada em 2026-12-04); `sintetico_*` foi escrita à mão no formato documentado.

use promo_core::{Centavos, pesquisa::Confianca};
use promo_ia::{ErroIa, Executor, ler_envelope, pesquisar_preco};

const LOGIN_EXPIRADO: &str = include_str!("fixtures/erro_login_expirado.json");
const SUCESSO: &str = include_str!("fixtures/sintetico_sucesso.json");

struct Gravado(&'static str);
impl Executor for Gravado {
    fn executar(&self, prompt: &str, schema: &str) -> Result<String, ErroIa> {
        assert!(prompt.contains("Produto: Barra de porta Domyos"));
        assert!(schema.contains("preco_alvo"));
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
    assert_eq!(r.pesquisa.preco_alvo, Centavos(22990));
    assert_eq!(r.pesquisa.confianca, Confianca::Media);
    assert_eq!(r.pesquisa.fontes[0].url, "https://www.zoom.com.br/barra");
    assert_eq!(r.custo_usd, Some(0.21));
}

#[test]
fn json_no_texto_com_cerca_tambem_serve() {
    let texto = "Aqui está:\n```json\n{\"produto\":\"X\",\"preco_alvo\":10,\"menor_preco_visto\":null,\"preco_tipico\":null,\"confianca\":\"baixa\",\"justificativa\":\"pouca coisa\",\"fontes\":[{\"url\":\"https://pelando.com.br/a\",\"descricao\":\"\",\"preco\":null,\"quando\":null}]}\n```";
    let env = serde_json::json!({"type":"result","subtype":"success","is_error":false,"result":texto}).to_string();
    let (v, _) = ler_envelope(&env).unwrap();
    assert_eq!(v["preco_alvo"], 10);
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
