"use strict";
// Janela do Promo. Texto vindo de posts e do banco entra só por textContent.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (sel) => document.querySelector(sel);

function el(tag, props = {}, ...filhos) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? "" : v);
  }
  for (const f of filhos.flat()) if (f !== null && f !== undefined && f !== false) e.append(f);
  return e;
}

const brl = new Intl.NumberFormat("pt-BR", { style: "currency", currency: "BRL" });
const reais = (centavos) => (centavos == null ? "" : brl.format(centavos / 100));
// Para o campo de edição: 23990 -> "239,90"
const reaisCampo = (centavos) => (centavos == null ? "" : (centavos / 100).toFixed(2).replace(".", ","));
const hora = (iso) =>
  iso ? new Date(iso).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—";

function relativo(iso) {
  if (!iso) return "";
  const s = Math.round((Date.now() - new Date(iso).getTime()) / 1000);
  const futuro = s < 0;
  const a = Math.abs(s);
  const t = a < 60 ? `${a}s` : a < 3600 ? `${Math.round(a / 60)} min` : a < 86400 ? `${Math.round(a / 3600)} h` : `${Math.round(a / 86400)} d`;
  return futuro ? `em ${t}` : `há ${t}`;
}

let avisoTimer;
function aviso(msg, erro = false) {
  const a = $("#aviso");
  // Com um diálogo modal aberto, só o que está dentro dele aparece na frente.
  (document.querySelector("dialog[open]") ?? document.body).append(a);
  a.textContent = msg;
  a.classList.toggle("erro", erro);
  a.hidden = false;
  clearTimeout(avisoTimer);
  avisoTimer = setTimeout(() => (a.hidden = true), erro ? 6000 : 2500);
}

async function chamar(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    aviso(String(e), true);
    throw e;
  }
}

// Botão de remover em dois cliques: o primeiro pede confirmação.
function botaoRemover(acao) {
  const b = el("button", { class: "sec perigo", type: "button", text: "Remover" });
  let armado = false;
  b.addEventListener("click", async () => {
    if (!armado) {
      armado = true;
      b.textContent = "Confirmar?";
      b.classList.add("confirmar");
      setTimeout(() => {
        armado = false;
        b.textContent = "Remover";
        b.classList.remove("confirmar");
      }, 3000);
      return;
    }
    await acao();
  });
  return b;
}

// ---------- abas ----------

let abaAtual = "alertas";
function mostrarAba(nome) {
  abaAtual = nome;
  for (const b of document.querySelectorAll("[data-aba]")) b.setAttribute("aria-selected", String(b.dataset.aba === nome));
  for (const s of document.querySelectorAll(".aba")) s.hidden = s.id !== `aba-${nome}`;
  carregar[nome]();
}
for (const b of document.querySelectorAll("[data-aba]")) b.addEventListener("click", () => mostrarAba(b.dataset.aba));

// ---------- status ----------

let statusAtual = null;
function desenharStatus(s) {
  statusAtual = s;
  const p = $("#status");
  p.classList.toggle("rodando", !!s.rodando);
  let txt;
  if (s.rodando) txt = "Varrendo os canais…";
  else if (!s.ultima) txt = s.pausado ? "Pausado" : "Primeira varredura em instantes";
  else {
    const falhas = s.falhas?.length ? ` · ${s.falhas.length} com falha` : "";
    const novos = s.novos_na_ultima ? ` · ${s.novos_na_ultima} novo(s)` : " · nada novo";
    const lojas = s.busca_ativa && s.busca_ultima ? ` · lojas ${relativo(s.busca_ultima)}` : "";
    txt = `Última varredura ${relativo(s.ultima)} · ${s.canais_ok} canais${lojas}${falhas}${novos}`;
    txt += s.pausado ? " · pausado" : s.proxima ? ` · próxima ${relativo(s.proxima)}` : "";
  }
  if (s.resumo && s.resumo.startsWith("nenhum canal")) txt = "Nenhum canal cadastrado: adicione na aba Canais";
  if (s.resumo && s.resumo.startsWith("nenhum monitor")) txt = "Nenhum monitor ativo: nada é lido até você criar um na aba Monitores";
  p.textContent = txt;
  p.title = s.resumo || "";
  $("#btn-pausar").textContent = s.pausado ? "Retomar" : "Pausar";
  $("#btn-escanear").disabled = !!s.rodando;
}

async function atualizarStatus() {
  const s = await invoke("status");
  desenharStatus(s);
  return s;
}
setInterval(() => statusAtual && desenharStatus(statusAtual), 15000);

$("#btn-escanear").addEventListener("click", () => chamar("escanear_agora"));
$("#btn-pausar").addEventListener("click", async () => {
  await chamar("definir_pausa", { pausado: !statusAtual?.pausado });
  await atualizarStatus();
});

// ---------- alertas ----------

function linkDoPost(origem) {
  const m = /(https:\/\/\S+)/.exec(origem || "");
  return m ? m[1] : null;
}

// Abrir a oferta ou o post conta como ler o alerta.
async function abrirAlerta(a, url) {
  await chamar("abrir_link", { url });
  if (!a.visto) await chamar("marcar_visto", { id: a.id });
}

// "há 14 h" entre duas datas
function intervalo(de, ate) {
  const m = Math.max(0, Math.round((new Date(ate) - new Date(de)) / 60000));
  return m < 60 ? `${m} min` : m < 2880 ? `${Math.round(m / 60)} h` : `${Math.round(m / 1440)} dias`;
}

function listaCondicoes(condicoes) {
  if (!condicoes?.length) return null;
  return el("ul", { class: "condicoes" }, condicoes.map((c) => el("li", { text: c })));
}

const nomeNivel = { pelando: "Pelando", quente: "Quente", morno: "Morno", frio: "Frio" };
const chipNivel = (n) => (n ? el("span", { class: `nivel ${n}`, text: nomeNivel[n] }) : null);

// Faixas em linha: "Pelando até R$ 1 · Quente até R$ 2 ..."
function linhaTermometro(t, normal) {
  if (!t) return null;
  const valores = { ...t, frio: normal };
  return el("div", { class: "termometro" }, Object.keys(nomeNivel).map((n) => el("span", {}, chipNivel(n), ` até ${reais(valores[n])}`)));
}

function itemAlerta(a) {
  const post = linkDoPost(a.origem);
  return el(
    "li",
    { class: `alerta${a.visto ? "" : " novo"}` },
    el(
      "div",
      {},
      el("div", { class: "titulo" }, chipNivel(a.nivel), a.nivel ? " " : null, a.titulo),
      el("div", { class: "meta", text: a.motivo }),
      a.recuperado
        ? el("div", {
            class: "atrasado",
            text: `Publicado ${hora(a.publicado_em)}, ${intervalo(a.publicado_em, a.criado_em)} antes de ser lido: saiu enquanto o app estava fechado`,
          })
        : null,
      listaCondicoes(a.condicoes)
    ),
    el("div", { class: "preco", text: reais(a.preco) }),
    el(
      "div",
      { class: "acoes" },
      a.loja ? el("span", { class: "chip", text: a.loja }) : null,
      el("span", { class: "meta", text: `${hora(a.criado_em)} · ${a.origem.split(" ")[0]}` }),
      el("span", { class: "espaco" }),
      a.visto
        ? null
        : el("button", { type: "button", class: "sec", text: "Marcar como lido", onclick: () => chamar("marcar_visto", { id: a.id }) }),
      el("button", { type: "button", text: "Abrir oferta", onclick: () => abrirAlerta(a, a.link) }),
      post && post !== a.link
        ? el("button", { type: "button", class: "sec", text: "Ver post", onclick: () => abrirAlerta(a, post) })
        : null
    ),
    el("details", {}, el("summary", { text: "Texto do post" }), el("pre", { text: a.texto }))
  );
}

async function carregarAlertas() {
  const lista = await chamar("alertas", { limite: 200 });
  const naoLidos = lista.filter((a) => !a.visto);
  const lidos = lista.filter((a) => a.visto);
  $("#lista-nao-lidos").replaceChildren(...naoLidos.map(itemAlerta));
  $("#lista-lidos").replaceChildren(...lidos.map(itemAlerta));
  $("#grupo-nao-lidos").hidden = naoLidos.length === 0;
  $("#grupo-lidos").hidden = lidos.length === 0;
  $("#n-nao-lidos").textContent = String(naoLidos.length);
  $("#n-lidos").textContent = String(lidos.length);
  $("#vazio-alertas").hidden = lista.length > 0;
  const badge = $("#badge");
  badge.hidden = naoLidos.length === 0;
  badge.textContent = String(naoLidos.length);
  $("#btn-vistos").disabled = naoLidos.length === 0;
}

$("#btn-vistos").addEventListener("click", async () => {
  await chamar("marcar_vistos");
  await carregarAlertas();
});

// ---------- histórico de preços ----------

function svgHistorico(itens) {
  const W = 500, H = 90, PL = 6, PR = 6, PT = 18, PB = 6;
  const precos = itens.map((i) => i.preco);
  const minP = Math.min(...precos);
  const maxP = Math.max(...precos);
  const span = maxP - minP || 1;
  const n = itens.length;
  const cx = (i) => PL + (n <= 1 ? (W - PL - PR) / 2 : (i / (n - 1)) * (W - PL - PR));
  const cy = (p) => PT + (1 - (p - minP) / span) * (H - PT - PB);

  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("class", "historico-svg");
  svg.setAttribute("aria-hidden", "true");

  const polyline = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
  polyline.setAttribute("points", itens.map((item, i) => `${cx(i)},${cy(item.preco)}`).join(" "));
  polyline.setAttribute("fill", "none");
  polyline.setAttribute("stroke", "var(--marca)");
  polyline.setAttribute("stroke-width", "1.5");
  svg.appendChild(polyline);

  // pontos de cada alerta
  for (let i = 0; i < n; i++) {
    const dot = document.createElementNS("http://www.w3.org/2000/svg", "circle");
    dot.setAttribute("cx", String(cx(i)));
    dot.setAttribute("cy", String(cy(itens[i].preco)));
    dot.setAttribute("r", itens[i].preco === minP ? "4" : "2.5");
    dot.setAttribute("fill", itens[i].preco === minP ? "var(--pelando)" : "var(--marca)");
    svg.appendChild(dot);
  }

  // rótulo do preço mínimo
  const minIdx = precos.indexOf(minP);
  const lx = cx(minIdx);
  const ly = cy(minP);
  const lbl = document.createElementNS("http://www.w3.org/2000/svg", "text");
  lbl.setAttribute("x", String(lx));
  lbl.setAttribute("y", String(Math.max(13, ly - 5)));
  lbl.setAttribute("text-anchor", minIdx < n / 2 ? "start" : "end");
  lbl.setAttribute("font-size", "11");
  lbl.setAttribute("fill", "var(--pelando)");
  lbl.textContent = reais(minP) + " ↓ mínimo";
  svg.appendChild(lbl);

  return svg;
}

function tabelaHistorico(itens) {
  const minP = Math.min(...itens.map((i) => i.preco));
  const linhas = itens.map((item) =>
    el(
      "tr",
      { class: item.preco === minP ? "historico-min" : "" },
      el("td", { class: "meta", text: hora(item.criado_em) }),
      el("td", { text: reais(item.preco) }),
      el("td", {}, chipNivel(item.nivel)),
      el("td", { class: "meta", text: item.titulo })
    )
  );
  return el(
    "table",
    { class: "historico-tabela" },
    el("thead", {}, el("tr", {},
      el("th", { text: "Data" }),
      el("th", { text: "Preço" }),
      el("th", { text: "Nível" }),
      el("th", { text: "Título do alerta" })
    )),
    el("tbody", {}, ...linhas)
  );
}

function detailsHistorico(monitorId) {
  const corpo = el("div", { class: "historico-corpo" });
  const details = el(
    "details",
    { class: "historico" },
    el("summary", { text: "Histórico de preços dos alertas" }),
    corpo
  );
  let carregado = false;
  details.addEventListener("toggle", () => {
    if (!details.open || carregado) return;
    carregado = true;
    corpo.textContent = "Carregando…";
    chamar("historico_precos", { monitorId }).then((itens) => {
      if (!itens.length) {
        corpo.textContent = "Nenhum alerta com preço registrado para este monitor ainda.";
        return;
      }
      corpo.replaceChildren(svgHistorico(itens), tabelaHistorico(itens));
    }).catch(() => {
      corpo.textContent = "Erro ao carregar o histórico.";
    });
  });
  return details;
}

// ---------- monitores ----------

let lojas = [];
const nomeLoja = (slug) => lojas.find((l) => l.slug === slug)?.nome ?? slug;

function descreverMonitor(m) {
  const partes = [];
  const c = m.casamento;
  if (c.algum.length) partes.push(`algum de: ${c.algum.join(", ")}`);
  if (c.todos.length) partes.push(`todos: ${c.todos.map((t) => (t.startsWith("re:") ? t : t.replaceAll("|", " ou "))).join(", ")}`);
  if (m.tipo === "produto" && !c.algum.length && !c.todos.length) partes.push("procura pelo título");
  if (c.nenhum.length) partes.push(`sem: ${c.nenhum.join(", ")}`);
  if (m.tipo === "produto") {
    if (m.preco_max != null && !m.termometro) partes.push(`até ${reais(m.preco_max)}`);
    if (m.desconto_min_pct != null) partes.push(`desconto ≥ ${m.desconto_min_pct}%`);
  } else {
    if (m.cupom_min_reais != null) partes.push(`cupom ≥ ${reais(m.cupom_min_reais)}`);
    if (m.cupom_min_pct != null) partes.push(`cupom ≥ ${m.cupom_min_pct}%`);
  }
  partes.push(m.lojas.length ? m.lojas.map(nomeLoja).join(", ") : "qualquer loja");
  return partes.join(" · ");
}

let buscaPorMonitor = new Map(); // monitor_id -> termo buscado nas lojas
let pesquisaAplicada = new Map(); // monitor_id -> pesquisa aplicada mais recente

async function carregarMonitores() {
  const [lista, pesqs, buscas] = await Promise.all([
    chamar("listar_monitores"),
    chamar("pesquisas", { monitorId: null }),
    chamar("buscas_dos_monitores"),
  ]);
  buscaPorMonitor = new Map(buscas);
  pesquisaAplicada = new Map();
  for (const p of pesqs) if (p.aplicada && p.monitor_id != null && !pesquisaAplicada.has(p.monitor_id)) pesquisaAplicada.set(p.monitor_id, p);
  $("#lista-monitores").replaceChildren(
    ...lista.map((m) =>
      el(
        "li",
        { class: `item${m.ativo ? "" : " inativo"}` },
        el(
          "div",
          { class: "corpo" },
          el("div", {}, el("span", { class: "chip", text: m.tipo === "cupom" ? "Cupom" : "Produto" }), el("span", { class: "nome", text: m.nome })),
          el("div", { class: "meta", text: descreverMonitor(m) }),
          m.nota ? el("div", { class: "meta", text: m.nota }) : null,
          buscaPorMonitor.has(m.id) ? el("div", { class: "meta", text: `busca nas lojas: “${buscaPorMonitor.get(m.id)}”` }) : null,
          linhaTermometro(m.termometro, m.preco_max),
          m.tipo === "produto" && !m.termometro
            ? el("div", { class: "meta", text: "sem termômetro: clique em Editar para pesquisar com IA ou preencher as faixas" })
            : null,
          origemPreco(m)
        ),
        el(
          "div",
          { class: "acoes" },
          el("label", { class: "check" },
            el("input", {
              type: "checkbox",
              checked: m.ativo,
              onchange: async (ev) => {
                await chamar("ativar_monitor", { id: m.id, ativo: ev.target.checked });
                await carregarMonitores();
              },
            }),
            "Ativo"
          ),
          el("button", { type: "button", class: "sec", text: "Editar", onclick: () => abrirMonitor(m) }),
          botaoRemover(async () => {
            await chamar("remover_monitor", { id: m.id });
            await carregarMonitores();
          })
        ),
        m.tipo === "produto" ? detailsHistorico(m.id) : null
      )
    )
  );
  $("#vazio-monitores").hidden = lista.length > 0;
}

const FAIXAS = ["pelando", "quente", "morno"];
const mesmosPrecos = (p, precoMax, t) => p.preco_max === precoMax && FAIXAS.every((n) => (p.termometro?.[n] ?? null) === (t?.[n] ?? null));

function origemPreco(m) {
  const p = pesquisaAplicada.get(m.id);
  if (!p || !mesmosPrecos(p, m.preco_max, m.termometro)) return null;
  return el("div", { class: "meta", text: `preço pesquisado pela IA em ${hora(p.criado_em)} · confiança ${nomeConfianca[p.confianca]} · ${p.fontes.length} fonte(s)` });
}

const nomeConfianca = { baixa: "baixa", media: "média", alta: "alta" };

const formM = $("#form-monitor");
const dlg = $("#dlg-monitor");

function ajustarTipo() {
  const cupom = formM.elements.tipo.value === "cupom";
  for (const g of formM.querySelectorAll(".so-produto")) g.hidden = cupom;
  for (const g of formM.querySelectorAll(".so-cupom")) g.hidden = !cupom;
  $("#rotulo-nome").textContent = cupom ? "Nome" : "O que você procura";
  formM.elements.nome.placeholder = cupom ? "Cupons grandes do Mercado Livre" : "Samsung WindFree Pro Energy 9000";
  resumirPalavras();
}

function resumirPalavras() {
  const f = formM.elements;
  const vazias = !f.todos.value.trim() && !f.algum.value.trim();
  const cupom = f.tipo.value === "cupom";
  $("#palavras-resumo").textContent = vazias ? (cupom ? "(nenhuma: qualquer cupom)" : "(opcional: sem elas vale o título)") : "(em uso no lugar do título)";
}

$("#btn-so-titulo").addEventListener("click", () => {
  for (const n of ["algum", "todos", "busca"]) formM.elements[n].value = "";
  resumirPalavras();
  atualizarPrevia();
});
for (const r of formM.elements.tipo) r.addEventListener("change", ajustarTipo);

function abrirMonitor(m) {
  formM.reset();
  $("#erro-monitor").hidden = true;
  $("#dlg-titulo").textContent = m ? `Editar monitor #${m.id}` : "Novo monitor";
  const f = formM.elements;
  f.id.value = m?.id ?? 0;
  f.nome.value = m?.nome ?? "";
  f.tipo.value = m?.tipo ?? "produto";
  f.algum.value = m?.casamento.algum.join(", ") ?? "";
  f.todos.value = m?.casamento.todos.join(", ") ?? "";
  f.nenhum.value = m?.casamento.nenhum.join(", ") ?? "";
  f.preco_max.value = reaisCampo(m?.preco_max);
  for (const n of FAIXAS) f[n].value = reaisCampo(m?.termometro?.[n]);
  f.desconto_min_pct.value = m?.desconto_min_pct ?? "";
  f.cupom_min_reais.value = reaisCampo(m?.cupom_min_reais);
  f.cupom_min_pct.value = m?.cupom_min_pct ?? "";
  f.avisar_horario_marcado.checked = m?.avisar_horario_marcado ?? true;
  f.nota.value = m?.nota ?? "";
  f.ativo.checked = m?.ativo ?? true;
  f.buscar_lojas.checked = m?.buscar_lojas ?? true;
  f.busca.value = m?.busca ?? "";
  for (const c of formM.querySelectorAll("[name=loja]")) c.checked = !!m?.lojas.includes(c.value);
  $("#palavras").open = !!(m && (m.casamento.algum.length || m.casamento.todos.length));
  pesquisaUsada = null;
  $("#ia-resultado").hidden = true;
  desenharIa();
  ajustarTipo();
  atualizarPrevia();
  dlg.showModal();
  f.nome.focus();
}

const numOuNull = (v) => (v.trim() === "" ? null : Number(v));

formM.addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const f = formM.elements;
  const cupom = f.tipo.value === "cupom";
  const form = {
    id: Number(f.id.value),
    nome: f.nome.value,
    tipo: f.tipo.value,
    ativo: f.ativo.checked,
    algum: f.algum.value,
    todos: f.todos.value,
    nenhum: f.nenhum.value,
    preco_max: cupom ? "" : f.preco_max.value,
    ...Object.fromEntries(FAIXAS.map((n) => [n, cupom ? "" : f[n].value])),
    desconto_min_pct: cupom ? null : numOuNull(f.desconto_min_pct.value),
    cupom_min_reais: cupom ? f.cupom_min_reais.value : "",
    cupom_min_pct: cupom ? numOuNull(f.cupom_min_pct.value) : null,
    lojas: [...formM.querySelectorAll("[name=loja]:checked")].map((c) => c.value),
    avisar_horario_marcado: f.avisar_horario_marcado.checked,
    nota: f.nota.value,
    buscar_lojas: f.buscar_lojas.checked,
    busca: f.busca.value,
  };
  try {
    const id = await invoke("salvar_monitor", { form });
    const digitado = Object.fromEntries(FAIXAS.map((n) => [n, Centavos(f[n].value)]));
    if (!cupom && pesquisaUsada && mesmosPrecos(pesquisaUsada, Centavos(f.preco_max.value), digitado)) {
      await invoke("aplicar_pesquisa", { pesquisaId: pesquisaUsada.id, monitorId: id });
    }
    dlg.close();
    aviso("Monitor salvo");
    await carregarMonitores();
  } catch (e) {
    const p = $("#erro-monitor");
    p.textContent = String(e);
    p.hidden = false;
    p.scrollIntoView({ block: "nearest" });
  }
});
// prévia do que será buscado nas lojas
function formParaPrevia() {
  const f = formM.elements;
  return {
    id: 0, nome: f.nome.value, tipo: f.tipo.value, ativo: true,
    algum: f.algum.value, todos: f.todos.value, nenhum: f.nenhum.value,
    preco_max: "", desconto_min_pct: null, cupom_min_reais: "", cupom_min_pct: null,
    lojas: [], avisar_horario_marcado: true, nota: "",
    buscar_lojas: f.buscar_lojas.checked, busca: f.busca.value,
  };
}
let previaTimer;
function atualizarPrevia() {
  clearTimeout(previaTimer);
  previaTimer = setTimeout(async () => {
    const p = $("#previa-busca");
    if (!formM.elements.buscar_lojas.checked) { p.textContent = "Só os canais do Telegram."; return; }
    if (statusAtual && statusAtual.busca_ativa === false) { p.textContent = "A busca nas lojas está desligada em Ajustes."; return; }
    const soTitulo = !formM.elements.todos.value.trim() && !formM.elements.algum.value.trim();
    const t = await invoke("previa_busca", { form: formParaPrevia() }).catch(() => null);
    p.textContent = t ? `Vai buscar: “${t}”. ${soTitulo ? "Do título, números e modelo são obrigatórios; em títulos longos pode faltar uma ou outra palavra." : "As palavras-chave, o preço e as lojas filtram o resultado."}` : "Escreva o que você procura.";
  }, 250);
}
for (const n of ["nome", "algum", "todos", "busca"]) formM.elements[n].addEventListener("input", () => {
  resumirPalavras();
  atualizarPrevia();
});
formM.elements.buscar_lojas.addEventListener("change", atualizarPrevia);

// ---------- pesquisa de preço com IA ----------

let pesquisaUsada = null;
let pesquisando = false;

// Só para comparar com os preços da pesquisa; a validação de verdade é no Rust.
function Centavos(txt) {
  const t = txt.replace(/R\$|\s/g, "").replace(/\./g, "").replace(",", ".");
  const n = Number(t);
  return t && Number.isFinite(n) ? Math.round(n * 100) : null;
}

function produtoDoForm() {
  const f = formM.elements;
  const nome = f.nome.value.toLowerCase();
  // Só o que o título ainda não diz; de um termo com grafias, a primeira basta.
  const termos = [f.todos.value, f.algum.value]
    .join(",")
    .split(",")
    .filter((t) => !t.trim().startsWith("re:"))
    .map((t) => t.split("|")[0].trim().replace(/!$/, ""))
    .filter((t) => t && !nome.includes(t.toLowerCase()));
  return termos.length ? `${f.nome.value.trim()} (${termos.join(", ")})` : f.nome.value.trim();
}

// Junta as proibidas sugeridas às que o usuário já tinha.
function somarProibidas(novas) {
  const atuais = formM.elements.nenhum.value.split(",").map((t) => t.trim()).filter(Boolean);
  const tem = new Set(atuais.map((t) => t.toLowerCase()));
  return [...atuais, ...novas.filter((t) => !tem.has(t.toLowerCase()))].join(", ");
}

function usarPesquisa(p, comPalavras) {
  const f = formM.elements;
  f.preco_max.value = reaisCampo(p.preco_max);
  for (const n of FAIXAS) f[n].value = reaisCampo(p.termometro?.[n]);
  pesquisaUsada = p;
  if (comPalavras) {
    f.todos.value = p.termos.todos.join(", ");
    f.algum.value = "";
    f.nenhum.value = somarProibidas(p.termos.nenhum);
    f.busca.value = "";
    $("#palavras").open = true;
    resumirPalavras();
    atualizarPrevia();
  }
  aviso("Sugestão preenchida: clique em Salvar para gravar");
}

function mostrarPesquisa(p) {
  const caixa = $("#ia-resultado");
  const extra = [
    p.menor_visto != null ? `menor visto ${reais(p.menor_visto)}` : null,
    `confiança ${nomeConfianca[p.confianca]}`,
    p.custo_usd != null ? `uso estimado: até US$ ${p.custo_usd.toFixed(2)}` : null,
  ].filter(Boolean);
  caixa.replaceChildren(
    el("div", { class: "meta", text: p.produto }),
    el("div", { class: "alvo", text: `Preço normal: ${reais(p.preco_max)}` }),
    linhaTermometro(p.termometro, p.preco_max),
    el("div", { class: "meta", text: extra.join(" · ") }),
    el("div", { text: p.justificativa }),
    p.termos
      ? el("div", {},
          el("div", { text: `Precisa ter: ${p.termos.todos.map((t) => t.replaceAll("|", " ou ")).join(" + ")}` }),
          p.termos.nenhum.length ? el("div", { text: `Não pode ter: ${p.termos.nenhum.join(", ")}` }) : ""
        )
      : el("div", { class: "meta", text: "Sem sugestão confiável de palavras-chave: deixe em branco para valer o título." }),
    el(
      "ul",
      {},
      p.fontes.map((fo) =>
        el(
          "li",
          {},
          el("a", { onclick: () => chamar("abrir_link", { url: fo.url }), text: fo.descricao || fo.url }),
          el("span", { class: "meta", text: [fo.preco != null ? ` ${reais(fo.preco)}` : "", fo.quando ? ` (${fo.quando})` : ""].join("") })
        )
      )
    ),
    el("div", { class: "linha-ia" },
      p.termos ? el("button", { type: "button", text: "Usar preços e palavras-chave", onclick: () => usarPesquisa(p, true) }) : null,
      el("button", { type: "button", class: p.termos ? "sec" : null, text: "Usar só os preços", onclick: () => usarPesquisa(p, false) })
    )
  );
  caixa.hidden = false;
}

$("#btn-ia").addEventListener("click", async () => {
  if (pesquisando) return;
  const produto = produtoDoForm();
  if (!produto) {
    aviso("Escreva primeiro o que você procura", true);
    return;
  }
  const botao = $("#btn-ia");
  const estado = $("#ia-estado");
  pesquisando = true;
  botao.disabled = true;
  const inicio = Date.now();
  const relogio = setInterval(() => (estado.textContent = `Pesquisando "${produto}"… ${Math.round((Date.now() - inicio) / 1000)}s`), 1000);
  try {
    const id = Number(formM.elements.id.value) || null;
    const p = await invoke("pesquisar_preco", { produto, detalhes: formM.elements.nota.value, monitorId: id });
    estado.textContent = "Pesquisa gravada. Confira antes de usar.";
    mostrarPesquisa(p);
  } catch (e) {
    estado.textContent = String(e);
  } finally {
    clearInterval(relogio);
    pesquisando = false;
    botao.disabled = !ia.ativa;
  }
});

$("#btn-cancelar").addEventListener("click", () => dlg.close());
$("#btn-novo-monitor").addEventListener("click", () => abrirMonitor(null));

// ---------- canais ----------

async function carregarCanais() {
  const lista = await chamar("listar_canais");
  $("#lista-canais").replaceChildren(
    ...lista.map((c) => {
      const descansando = c.descanso_ate && new Date(c.descanso_ate) > new Date();
      return el(
        "li",
        { class: `item${c.ativo ? "" : " inativo"}` },
        el(
          "div",
          { class: "corpo" },
          el("div", { class: "nome", text: `@${c.nome}` }),
          el(
            "div",
            { class: "meta" },
            c.ultima_leitura ? `lido ${relativo(c.ultima_leitura)} · último post ${c.ultimo_post ?? "—"}` : "ainda não lido",
            descansando ? el("span", { class: "chip ruim", text: ` descansando até ${hora(c.descanso_ate)}` }) : null
          ),
          c.ultimo_erro ? el("div", { class: "meta erro", text: c.ultimo_erro }) : null
        ),
        el(
          "div",
          { class: "acoes" },
          el("label", { class: "check" },
            el("input", {
              type: "checkbox",
              checked: c.ativo,
              onchange: async (ev) => {
                await chamar("ativar_canal", { nome: c.nome, ativo: ev.target.checked });
                await carregarCanais();
              },
            }),
            "Ativo"
          ),
          el("button", { type: "button", class: "sec", text: "Abrir", onclick: () => chamar("abrir_link", { url: `https://t.me/s/${c.nome}` }) }),
          botaoRemover(async () => {
            await chamar("remover_canal", { nome: c.nome });
            await carregarCanais();
          })
        )
      );
    })
  );
}

$("#form-canal").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const campo = $("#novo-canal");
  const nome = await chamar("adicionar_canal", { nome: campo.value });
  campo.value = "";
  aviso(`@${nome} adicionado`);
  await carregarCanais();
});

// ---------- Discord ----------

async function carregarDiscord() {
  const st = await chamar("discord_status");
  const configurado = st.configurado;
  const ativo = st.ativo;
  // campo de URL: vazio quando não configurado; placeholder indica estado
  const campo = $("#dc-url");
  campo.placeholder = configurado
    ? "(configurado — cole a URL para substituir)"
    : "https://discord.com/api/webhooks/…";
  campo.value = "";
  $("#dc-remover").hidden = !configurado;
  const chk = $("#dc-ativo");
  chk.disabled = !configurado;
  chk.checked = ativo && configurado;
  $("#dc-testar").disabled = !configurado || !ativo;
}

$("#dc-salvar").addEventListener("click", async () => {
  const url = $("#dc-url").value.trim();
  if (!url) {
    aviso("Digite a URL do webhook antes de salvar", true);
    return;
  }
  try {
    await invoke("discord_salvar_webhook", { url });
    aviso("URL do webhook salva");
    await carregarDiscord();
  } catch (e) {
    aviso(String(e), true);
  }
});

$("#dc-remover").addEventListener("click", async () => {
  try {
    await invoke("discord_salvar_webhook", { url: "" });
    aviso("Webhook removido");
    await carregarDiscord();
  } catch (e) {
    aviso(String(e), true);
  }
});

$("#dc-ativo").addEventListener("change", async (ev) => {
  try {
    const ativo = await chamar("discord_definir_ativo", { ativo: ev.target.checked });
    ev.target.checked = ativo;
    $("#dc-testar").disabled = !ativo;
    aviso(ativo ? "Alertas do Discord ativados" : "Alertas do Discord desativados");
  } catch (e) {
    ev.target.checked = !ev.target.checked;
    aviso(String(e), true);
  }
});

$("#dc-testar").addEventListener("click", async () => {
  const btn = $("#dc-testar");
  btn.disabled = true;
  try {
    await chamar("discord_testar");
    aviso("Mensagem de teste enviada para o Discord");
  } catch (e) {
    aviso(String(e), true);
  } finally {
    btn.disabled = false;
  }
});

// ---------- ajustes ----------

async function carregarAjustes() {
  const s = await atualizarStatus();
  $("#aj-windows").checked = s.iniciar_com_windows;
  $("#aj-intervalo").value = s.intervalo_min || 2;
  $("#aj-banco").textContent = s.banco;
  $("#aj-som").value = s.som;
  $("#aj-busca").checked = s.busca_ativa;
  $("#aj-busca-int").value = s.busca_intervalo_min || 30;
  await carregarDiscord();
}
async function salvarBusca() {
  try {
    await chamar("definir_busca_lojas", { ligada: $("#aj-busca").checked, intervaloMin: Number($("#aj-busca-int").value) });
    aviso($("#aj-busca").checked ? `Buscando nas lojas a cada ${$("#aj-busca-int").value} min` : "Busca nas lojas desligada");
  } catch {
    await carregarAjustes();
  }
}
$("#aj-busca").addEventListener("change", salvarBusca);
$("#aj-busca-int").addEventListener("change", salvarBusca);
$("#aj-som").addEventListener("change", async (ev) => {
  await chamar("definir_som", { som: ev.target.value });
  await chamar("testar_alerta");
});
$("#aj-testar").addEventListener("click", () => chamar("testar_alerta"));
$("#aj-windows").addEventListener("change", async (ev) => {
  try {
    const ligado = await chamar("definir_inicio_windows", { ligado: ev.target.checked });
    ev.target.checked = ligado;
    aviso(ligado ? "Vai iniciar com o Windows" : "Não inicia mais com o Windows");
  } catch {
    ev.target.checked = !ev.target.checked;
  }
});
$("#aj-intervalo").addEventListener("change", async (ev) => {
  const n = Number(ev.target.value);
  try {
    await chamar("definir_intervalo", { minutos: n });
    aviso(`Varrendo a cada ${n} min`);
  } catch {
    ev.target.value = statusAtual?.intervalo_min ?? 2;
  }
});

// ---------- IA (opcional) ----------

const URL_INSTALAR_CLAUDE = "https://docs.anthropic.com/en/docs/claude-code/setup";
let ia = { instalado: false, logado: false, ativa: false };

function desenharIa() {
  const sit = $("#ia-situacao");
  sit.classList.toggle("ok", ia.logado);
  if (ia.erro) sit.textContent = `Não consegui verificar: ${ia.erro}`;
  else if (!ia.instalado) sit.textContent = "Claude Code não está instalado neste computador.";
  else if (!ia.logado) sit.textContent = "Claude Code instalado, mas sem login.";
  else {
    const plano = ia.metodo === "claude.ai" ? `assinatura ${ia.plano ?? "do Claude"}` : "conta de API (cobrada por uso)";
    sit.textContent = `Conectado (${plano}).`;
  }
  $("#ia-instalar").hidden = ia.instalado;
  $("#ia-conectar").hidden = !ia.instalado || ia.logado;
  const caixa = $("#ia-ativa");
  caixa.disabled = !ia.logado;
  caixa.checked = ia.ativa;
  // botão do formulário de monitor
  const b = $("#btn-ia");
  b.disabled = !ia.ativa || pesquisando;
  if (!pesquisando) {
    $("#ia-estado").textContent = ia.ativa
      ? "Usa o Claude Code da sua assinatura; leva alguns minutos."
      : "🔒 Requer assinatura do Claude: conecte e ative em Ajustes.";
    $("#ia-estado").classList.toggle("bloqueado", !ia.ativa);
  }
}

async function atualizarIa() {
  try {
    ia = await invoke("ia_status");
  } catch (e) {
    ia = { instalado: false, logado: false, ativa: false, erro: String(e) };
  }
  desenharIa();
}

$("#ia-instalar").addEventListener("click", () => chamar("abrir_link", { url: URL_INSTALAR_CLAUDE }));
$("#ia-conectar").addEventListener("click", async () => {
  await chamar("ia_conectar");
  $("#ia-situacao").textContent = "Termine o login na janela que abriu e no navegador; depois clique em Verificar de novo.";
});
$("#ia-verificar").addEventListener("click", async () => {
  $("#ia-situacao").textContent = "Verificando…";
  await atualizarIa();
});
$("#ia-ativa").addEventListener("change", async (ev) => {
  try {
    ia.ativa = await chamar("ia_definir_ativa", { ativa: ev.target.checked });
  } catch {
    ia.ativa = false;
  }
  desenharIa();
});

// ---------- atualização ----------

let atualizacao = { atual: "", disponivel: null };
let instalando = false;

function desenharAtualizacao() {
  const d = atualizacao.disponivel;
  $("#at-situacao").classList.toggle("ok", !d);
  $("#at-situacao").textContent = d
    ? `Versão ${d.versao} disponível (você tem a ${atualizacao.atual}).`
    : `Versão ${atualizacao.atual}.`;
  $("#at-notas").hidden = !d?.notas;
  $("#at-notas").textContent = d?.notas ?? "";
  $("#at-instalar").hidden = !d;
  $("#faixa-atualizacao").hidden = !d;
  if (d && !instalando) $("#faixa-texto").textContent = `Versão ${d.versao} do Promo disponível.`;
}

async function verificarAtualizacao() {
  const b = $("#at-verificar");
  b.disabled = true;
  try {
    atualizacao = await invoke("verificar_atualizacao");
    desenharAtualizacao();
    if (!atualizacao.disponivel) aviso("Você já está na versão mais recente");
  } catch (e) {
    aviso(`Não consegui procurar atualização: ${e}`, true);
  } finally {
    b.disabled = false;
  }
}

async function instalarAtualizacao() {
  if (instalando) return;
  instalando = true;
  for (const b of [$("#at-instalar"), $("#faixa-instalar")]) b.disabled = true;
  $("#faixa-texto").textContent = "Baixando a atualização…";
  try {
    await chamar("instalar_atualizacao");
  } catch {
    instalando = false;
    for (const b of [$("#at-instalar"), $("#faixa-instalar")]) b.disabled = false;
    desenharAtualizacao();
  }
}

$("#at-verificar").addEventListener("click", verificarAtualizacao);
$("#at-instalar").addEventListener("click", instalarAtualizacao);
$("#faixa-instalar").addEventListener("click", instalarAtualizacao);

// ---------- início ----------

const carregar = {
  alertas: carregarAlertas,
  monitores: carregarMonitores,
  canais: carregarCanais,
  ajustes: async () => {
    await carregarAjustes();
    await atualizarIa();
  },
};

(async () => {
  lojas = await chamar("lojas");
  $("#lojas").replaceChildren(
    ...lojas.map((l) => el("label", { class: "check" }, el("input", { type: "checkbox", name: "loja", value: l.slug }), l.nome))
  );
  await atualizarStatus();
  await carregarAlertas();
  atualizarIa();
  await listen("status", (ev) => {
    const antes = statusAtual?.rodando;
    desenharStatus({ ...statusAtual, ...ev.payload });
    if (antes && !ev.payload.rodando && abaAtual === "canais") carregarCanais();
  });
  await listen("alertas-novos", () => carregarAlertas());
  await listen("alertas-lidos", () => carregarAlertas());
  atualizacao = await invoke("atualizacao_status");
  desenharAtualizacao();
  await listen("atualizacao", (ev) => {
    atualizacao = ev.payload;
    desenharAtualizacao();
  });
  await listen("atualizacao-progresso", (ev) => {
    const pct = ev.payload;
    $("#faixa-texto").textContent = pct == null ? "Baixando a atualização…" : `Baixando a atualização… ${pct}%`;
  });
})();
