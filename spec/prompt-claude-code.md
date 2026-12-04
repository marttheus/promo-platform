# Prompt — promo-platform em Rust (pra colar no Claude Code)

Você vai desenvolver, em Rust, uma plataforma pessoal de busca de promoções. O repo é `D:\Development\promo-platform`, um workspace Cargo com git local. Não crie repo remoto nem faça push. Não mexa em nada fora dessa pasta. Faça um commit pequeno por mudança verificada. Se faltar rustup/cargo, pare e me avise antes de instalar.

## Contexto

Hoje a busca roda em scripts Python (num outro computador) mais um assistente que avalia e manda os alertas. Esses scripts são a especificação: copiei pra `D:\Development\promo-platform\spec\` (ajuste o caminho se for outro):
- `tg_scan.py`: lê canais PÚBLICOS do Telegram pela prévia web `https://t.me/s/<canal>` (HTTP puro, sem login) a cada 2 min. Lista de canais em `canais_publicos.txt`. Gera `candidatos/telegram.jsonl`.
- `price_scan.py`: lê preços das URLs de `precos_alvo.csv` + `produtos.json` a cada 10 min (Zoom com espelho no Buscapé, AchaPromo, Amazon via `curl_cffi`, que imita TLS de navegador). Gera `precos_olheiro.csv` e `candidatos/precos.jsonl`.
- `common.py`: carga de produtos, match por alias/regex, `brl`, dedupe.
- `produtos.json`: aliases e regex por modelo (campos forte/fraco/precisa/excluir).
- `runner.sh`: loop com pidfile e flock (não tem cron). `novos.sh`: cursor por offset que mostra só candidatos novos; vazio = silêncio.
- `README.md` do handoff: fontes, regras de avaliação, limites e lista de alvos.
- `pega-oferta/` (repo de estudo, Next.js + SQLite, MIT): referência pra ideias, não pra portar inteiro.

## Formatos que NÃO podem quebrar (compatibilidade byte a byte de cabeçalho e colunas)

- `precos_alvo.csv` (só leitura, nunca escreva): `modelo,preco_alvo,menor_historico,data_menor,loja_menor,preco_atual_aprox,fonte_url,observacao`
- `historico_semanal.csv`: `data_hora,produto,loja,preco_vitrine,preco_pix,preco_cartao,parcelas_sem_juros,cupom,desconto_cupom,preco_final,zoom_min_40d,zoom_mediana,ref_min_base,observacao`
- `precos_olheiro.csv`: grave SÓ o schema novo de 11 colunas `data_hora,produto_id,modelo,fonte,status,preco_min,vendedor_min,n_ofertas,avisar_ate,url,erro` (o arquivo antigo mistura um schema de 6 colunas; trate isso na leitura e não reproduza).
- `candidatos/telegram.jsonl`: chaves `ts,post_hora,canal,post_url,links,texto,tipo,codigos,off_reais,off_pct,horario_marcado`; `tipo` é `produto` | `cupom` | `preco`.
- `alertas_enviados.log` (log de dedupe, append com flock/lock de arquivo): linha `data-hora | bot | produto/cupom | loja | preço | link`, ex.: `2026-11-27 12:03 | Olheiro Preços BF | TCL C7K 65 QD-Mini LED | Amazon | 3999.98 | https://...`
- Teto de alerta: `max(alvo, menor*1.03, avisar_ate_extra)`, limitado por `teto` quando existir.

## Como trabalhar

- Uma fatia vertical por vez, rodando de ponta a ponta antes de começar a próxima.
- Modele o domínio em tipos e concentre validação nas fronteiras (parse de HTML/CSV/JSON vira tipo válido ou erro explícito; o miolo não revalida).
- I/O idempotente: rodar duas vezes não duplica candidato nem linha de log.
- Toda tarefa repetitiva vira subcomando da CLI (ex.: `promo tg-scan`, `promo price-scan`, `promo novos`, `promo run`), com `--dry-run` e `--fresh` equivalentes a `TG_DRY`/`TG_FRESH`.
- Modo shadow por padrão: escreva em arquivos separados (`telegram.shadow.jsonl`, `precos_olheiro.shadow.csv`, `state.shadow/`). Nunca escreva nos arquivos de produção até eu dar ok.
- Só diga "pronto" com prova: `cargo build`, `cargo clippy -- -D warnings`, `cargo test` (testes de comportamento com fixtures de HTML reais salvos) e uma rodada real contra as fontes, comparada com a saída do script Python equivalente. Documente as diferenças.

## Modelo de domínio (ponto de partida)

- `Produto`: id, csv_modelo, modelo, alvo, menor_historico, avisar_ate, teto?, forte/fraco/precisa/excluir, urls, ativo, nota, cep.
- `Oferta`: preco, preco_antigo?, vendedor, fonte, url, pagina, disponivel, id_produto_loja? (ASIN/MLB/etc.).
- `Loja`: host + estrategia (`HttpSimples` | `TlsImpersonate` | `ApiPublica` | `Manual`).
- `PostTelegram`: canal, num, post_url, dt, texto, links.
- `Cupom`: codigos, off_reais, off_pct, minimo?, teto?, validade?, horario_marcado, exige_cartao_mp_visa?, vale_1p_full?.
- `Candidato`: tipo (produto | cupom | preco) + campos dos jsonl + dentro_regra.
- `LeituraPreco`: a linha de 11 colunas.
- `Alerta`: dt, bot, item, loja, preco_txt, link.
- `PrecoEfetivo` = vitrine − cupom − cashback (com teto) + frete (por CEP). Cashback do Shopping Inter só sobre o produto (não frete, não soma com cupom de fora).
- `EscolhaPagamento`: Pix vs parcelado sem juros. d = 1 − pix/total; prazo médio (n+1)/2 meses; compara d/prazo com 100% do CDI ao mês (~1,07%, parametrizável).

## Regras de negócio complementares (seção 7 do `spec\README-handoff.md`, implementar no crate de domínio)

- Padrão é parcelar sem juros e deixar o dinheiro rendendo; Pix só ganha quando o desconto mensal equivalente supera 100% do CDI. Teste: R$1.490 à vista contra R$1.640 em 3x dá Pix.
- Valor presente do parcelado sem juros: descontar cada parcela pelo CDI mensal (~1,07%, parametrizável). Teste: R$5.400 em 27x vale ~R$4.670 hoje, então R$5.020 à vista não compensa.
- Parcelado com juros é um tipo distinto, sempre sinalizado, nunca equivalente ao sem juros.
- Limite do cartão Mercado Pago: R$6.300 (configurável). Candidato acima disso é marcado e não sugerido. Cupom exclusivo MP exige esse cartão.
- Cashback (Méliuz, Inter etc.): respeitar teto, prazo e regras de rastreio da campanha (ex.: Méliuz 20% no AliExpress com teto de R$100); incide só no produto, nunca no frete.
- Frete: fora de Amazon e ML quase sempre tem e geralmente não compensa; sempre somar o frete das outras lojas e priorizar Amazon/ML com frete grátis.
- Cupom único anunciado vira candidato imediato mesmo sem item da lista no alvo, com loja, horário, condições e itens da lista que poderiam valer com ele.
- Foguinho só com preço validado (link aberto e conferido); o Rust marca `validado` mas não atribui foguinho sem isso.

## Fases

1. **`tg-scan` em shadow.** Lê os canais de `canais_publicos.txt` via `t.me/s/<canal>`, extrai posts, cupons (códigos, R$ off, % off, horário marcado) e produtos casados com `produtos.json`, faz dedupe contra o log (só leitura) e o state shadow, grava `telegram.shadow.jsonl`. Prova: com os mesmos HTML salvos e numa janela real, os candidatos batem com o `tg_scan.py` em tipo, canal, post_url, produto/códigos e preço.
2. **Crate de domínio:** carga de produtos, match de alias, parse de preço BRL, `already_alerted`, `PrecoEfetivo`, Pix×CDI. Prova: testes dourados contra o `common.py` e o caso real R$5.020 à vista contra R$5.400 em 27x sem juros.
3. **`price-scan` shadow, só fontes fáceis:** Zoom, Buscapé, AchaPromo, lojas VTEX (Decathlon, Bravus). Prova: status/preco_min/vendedor iguais ao Python nas mesmas URLs.
4. **Amazon** com crate de impersonação TLS (avaliar `rquest`/`wreq` frente ao `curl_cffi`). Prova: parse nos HTML salvos + rodada ao vivo limitada. Se não der, a fonte fica via agregador.
5. **Runner + `novos`:** loop com lock de instância única (pidfile + lock de arquivo, funcionando no Windows), cursor por offset. Primeiro shadow, depois rodando junto com o Python.
6. **Shopping do Inter:** API pública sem login (busca, `__NEXT_DATA__`, lojas/`fullCashback`) entrando no preço efetivo.
7. **Cupom Maluco do ML:** no começo só detectar no Telegram cupom com horário marcado e mapear na lista.
8. **Promobit/Pechinchou** (ideia do pega-oferta) via `__NEXT_DATA__`, filtrado pela lista, pausa de 1,2 s entre requisições e descanso de 15 min em 403/429.
9. **Magalu e Mercado Livre:** só API oficial/afiliados. Se não houver, ficam manuais.
10. **Grupos privados (opcional, depois):** só pela API oficial MTProto (`grammers`), só leitura, com api_id/api_hash meus. Nunca Telegram Web, nunca enviar mensagem.

## O que aproveitar do pega-oferta

Parser de preço que ignora parcela, frete, mínimo e cashback e entende "de R$ X por R$ Y"; detecção de cupom mais conservadora (stopwords maiores); dedupe por ASIN/MLB/Shopee/Ali + título normalizado; filtro de palavras bloqueadas (usado, recondicionado etc.); leitura de OG/JSON-LD. Fica de fora: WhatsApp, tags de afiliado, APIs Shopee/Awin, painel, disparo em grupos, a nota 0–100 deles.

## Riscos conhecidos

- Magalu deu 403 em 15 de 16 fetches; Mercado Livre dá captcha. Não contorne.
- Termolar devolveu 429 várias vezes: respeite rate limit com backoff.
- Há produtos no `produtos.json` sem `fonte_url` válida no CSV (383 erros MissingSchema no Python): trate como erro de dado na fronteira, logue e siga.

## Limites inegociáveis

Nunca comprar, adicionar ao carrinho, mexer em checkout ou endereço, postar em grupo, mandar mensagem pra ninguém, editar `precos_alvo.csv`, burlar captcha/bloqueio (sem cookie copiado, sem API interna), nem gravar CPF ou credenciais em arquivo. Se uma loja bloquear, pare essa fonte e me proponha alternativa legítima. Quando nada bate o alvo, silêncio.

## Comece por

1. Rode e me mostre: `git status -sb`, `git log --oneline -15`, os `Cargo.toml`, `rustc --version`, `cargo --version`, `rustup show`.
2. Leia os scripts em `spec\` e me devolva um plano curto da fase 1 (tipos, crates, fixtures, critério de paridade).
3. Só depois do meu ok, implemente a fase 1.
