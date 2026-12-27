"use strict";
// Pop-up do canto. Texto de posts entra só por textContent.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const DURACAO_MS = 12000;
const $ = (s) => document.querySelector(s);

function el(tag, cls, texto) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (texto != null) e.textContent = texto;
  return e;
}

// Fecha sozinho depois de DURACAO_MS; com o mouse em cima, o tempo para.
let restante = DURACAO_MS;
let inicio = 0;
let timer;
function contar() {
  clearTimeout(timer);
  inicio = Date.now();
  timer = setTimeout(fechar, restante);
}
function reiniciarTempo() {
  restante = DURACAO_MS;
  const barra = $("#tempo");
  barra.classList.remove("correndo");
  void barra.offsetWidth; // reinicia a animação
  barra.style.setProperty("--duracao", `${DURACAO_MS}ms`);
  barra.classList.add("correndo");
  if (!document.body.matches(":hover")) contar();
}
document.body.addEventListener("mouseenter", () => {
  clearTimeout(timer);
  restante = Math.max(1500, restante - (Date.now() - inicio));
});
document.body.addEventListener("mouseleave", contar);

function fechar() {
  clearTimeout(timer);
  invoke("fechar_popup");
}

function desenhar(c) {
  const lista = $("#itens");
  lista.replaceChildren(
    ...c.itens.map((i) => {
      const li = el("li", "popup-item");
      li.append(el("div", "popup-titulo", i.titulo));
      if (i.preco) {
        const preco = el("div", "popup-preco", i.preco);
        if (i.nivel) preco.append(" ", el("span", `nivel ${i.nivel}`, i.nivel));
        li.append(preco);
      }
      li.append(el("div", "popup-detalhe", i.detalhe));
      if (i.aviso) li.append(el("div", "popup-aviso", i.aviso));
      if (i.condicoes?.length) {
        const ul = el("ul", "popup-condicoes");
        for (const c of i.condicoes) ul.append(el("li", null, c));
        li.append(ul);
      }
      if (i.link) {
        const b = el("button", "popup-abrir", "Abrir oferta");
        b.type = "button";
        b.addEventListener("click", () => {
          invoke("abrir_link", { url: i.link });
          if (i.id != null) invoke("marcar_visto", { id: i.id });
          fechar();
        });
        li.append(b);
      }
      return li;
    }),
  );
  const mais = $("#mais");
  mais.hidden = c.mais === 0;
  mais.textContent = c.mais === 1 ? "+1 alerta — ver todos" : `+${c.mais} alertas — ver todos`;
  reiniciarTempo();
  // A janela segue a altura do conteúdo e se encaixa no canto.
  requestAnimationFrame(() => invoke("posicionar_popup", { altura: document.documentElement.scrollHeight }));
}

$("#fechar").addEventListener("click", fechar);
$("#mais").addEventListener("click", () => {
  invoke("mostrar_janela");
  fechar();
});
document.addEventListener("keydown", (e) => e.key === "Escape" && fechar());

listen("popup", (e) => desenhar(e.payload));
invoke("conteudo_popup").then(desenhar);
