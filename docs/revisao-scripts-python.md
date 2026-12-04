# Revisão dos scripts Python (`spec\`) — 2026-12-04

Rodados de verdade nesta máquina, numa cópia isolada (`.spec-run/`, fora do git), com
`requests`, `beautifulsoup4`, `lxml`, `curl_cffi` e `tzdata` num venv (`.venv-spec/`).
Nada em `spec\` foi alterado.

Para rodar no Windows foi preciso: trocar `fcntl` por um stub (só existe no Linux) e
instalar `tzdata` (o Windows não tem a base de fusos que o `zoneinfo` usa).

## Resumo

| Script | A mecânica funciona? | Está monitorando algo útil? |
|---|---|---|
| `tg_scan.py` | Sim: 10/10 canais lidos, 102 posts novos na janela de 90 min, 5 cupons | **Não para produtos**: 0 produtos casáveis com os dados atuais |
| `price_scan.py` | Sim, com dados bons: 8/8 fontes ok (Zoom, Buscapé, AchaPromo, KaBuM, Decathlon, Bravus) | **Não**: com o CSV real só carrega 2 produtos e as 2 fontes falham (0/2) |
| `runner.sh` | — | **Parou sozinho em 28/11 23:59** (prazo fixo no código) |
| `legado/olheiro_scan.py` | — | Também encerra após 28/11 |

A impressão de que "não estava funcionando" se confirma, mas o motivo principal são
os **dados e o prazo**, não o HTTP: o runner morreu em 28/11, e mesmo rodando, a lista
de produtos efetiva está vazia.

## Por que nada de produto é monitorado

1. `produtos.json`: quase todo produto tem `"excluir": [".*"]`, que derruba qualquer texto.
   Só coador e garrafa não têm.
2. `load_products()` descarta produto cuja `nota` contém "nao alertar" (todas as TVs, Lorenzetti,
   ProSocks, Gillette etc.).
3. `precos_alvo.csv`: barra Corength e Bravus têm "nao alertar na BF" na `observacao` e são
   descartados — mas o README diz que são justamente os alvos que restam para dezembro.
4. Sobram coador (sem `fonte_url`) e garrafa — que o README diz que foram abandonados.
5. 14 produtos do JSON não têm linha no CSV (`WARN ... sem linha no CSV`).

## Bugs encontrados

### `price_scan.py` / `common.py`
- **`fonte_url` vazia vira URL `""`** → `requests` lança `MissingSchema` a cada rodada (origem dos
  383 erros). Deveria ser descartada na carga.
- **CSV com schema misturado**: se `precos_olheiro.csv` já existe (com o cabeçalho antigo de 6
  colunas, como na amostra), as linhas novas de 11 colunas são anexadas embaixo dele.
- Termolar responde **HTTP 429**; o script tenta 2× com 2 s de pausa e desiste, sem descanso entre
  rodadas (bate de novo 10 min depois).
- Sem modo `--dry-run`: toda execução grava CSV, candidatos e estado.
- `price_emitted.json` nunca expira: depois de emitir um preço, só re-emite se cair mais.

### `tg_scan.py` — parser de preço (`prices()`)
Testado com textos sintéticos:

| Texto | Python devolve | Problema |
|---|---|---|
| `R$ 50 OFF acima de R$ 199` | `[50, 199]` | valor do cupom e compra mínima viram "preço"; com teto 264 o filtro `>= 0.3*teto` deixa **199 como preço → alerta falso "dentro da regra"** |
| `por 10x de R$ 25,00` | `[10]` | o `por` captura o número de parcelas; a parcela real é descartada |
| `R$ 239,90 + frete R$ 19,90` | `[239.9, 19.9]` | frete entra como preço (salvo pelo filtro de 30%) |
| `R$ 279 com R$ 40 de cashback` | `[279, 40]` | cashback entra como preço |
| `De R$ 299,99 por R$ 239,90` | `[299.99, 239.9]` | ok (usa o mínimo), mas não sabe qual é o "de" |

### `tg_scan.py` — detecção de cupom (`coupon_info()`)
Visto ao vivo em 04/12:
- `CUPOM MAGALU APP ... CUPOMAPPNATALINO` → códigos `MAGALU` (palavra comum) e, em outro post,
  `APPNATALINO` (pedaço de `CUPOMAPPNATALINO`: a regex `cupo(m|ns)` não exige `\b` antes,
  então casa dentro do próprio código). Mesmo caso: `CUPOM5000TVSSG` → `5000TVSSG`.
- `SAIUU CUPOM MERCADO LIVRE!` → código `MERCADO`.
- `... 60W AVTE01 ... Cupom aqui` → código `AVTE01` (é o modelo do ventilador).
- `OFF_PCT_RX` aceita qualquer `NN%` (o sufixo OFF é opcional).
- Cupom sem código usa o `post_url` como chave de dedupe: o mesmo cupom em 3 canais vira 3 candidatos.

### Outros
- `MAX_AGE_MIN=90`: se o app ficar parado mais de 90 min, posts no meio se perdem (o `last` avança
  mesmo assim).
- `common.log()` abre arquivo sem encoding explícito (quebra no Windows com acento/emoji).
- Prazos fixos no código (28/11) em `runner.sh` e `olheiro_scan.py`.

## O que funciona e vale manter
- Leitura de `t.me/s/<canal>` com HTTP simples: estável, 10/10 canais.
- JSON-LD `Offer` genérico: funcionou em Zoom, Buscapé, AchaPromo, KaBuM, Decathlon e Bravus.
- Espelho Zoom → Buscapé.
- Dedupe contra o log de alertas por link, código e produto+preço.
- Teto `max(alvo, menor*1.03, extra)` limitado por `teto`.

## Consequência para o app novo
A primeira bateria porta o comportamento atual (com testes que documentam os bugs acima como
casos conhecidos), e em seguida cada bug vira teste vermelho → correção:
parser de preço que ignora mínimo/parcela/frete/cashback e entende "de X por Y"; cupom com `\b`,
stopwords maiores e sem modelo de produto; URL vazia rejeitada na carga; backoff por fonte em 429;
nenhum prazo fixo; nenhum produto embutido — tudo vem dos monitores configurados.
