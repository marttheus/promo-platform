#!/usr/bin/env python3
"""price_scan: le precos das fontes conhecidas (Zoom, Buscape, AchaPromo, Amazon, Decathlon, lojas VTEX...)
via HTTP puro, em paralelo. Grava leituras em bf/precos_olheiro.csv e candidatos em bf/candidatos/precos.jsonl."""
import csv, html, json, os, re, sys, time
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import urlparse
import requests
try:
    from curl_cffi import requests as cffi  # imita TLS do Chrome: passa no anti-bot da Amazon
except ImportError:
    cffi = None
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import common as C

OUT_CSV = os.path.join(C.BF, "precos_olheiro.csv")
OUT_CAND = os.path.join(C.CAND, "precos.jsonl")
EMITTED = os.path.join(C.STATE, "price_emitted.json")
FIELDS = ["data_hora", "produto_id", "modelo", "fonte", "status", "preco_min", "vendedor_min", "n_ofertas", "avisar_ate", "url", "erro"]


def walk_offers(d, out):
    if isinstance(d, dict):
        t = d.get("@type")
        if t == "Offer" and d.get("price") not in (None, "", 0):
            out.append(d)
        for k, v in d.items():
            walk_offers(v, out)
    elif isinstance(d, list):
        for v in d:
            walk_offers(v, out)


def seller_of(o, default):
    s = o.get("offeredBy") or o.get("seller") or default
    if isinstance(s, dict):
        s = s.get("name") or default
    return str(s)


def parse(url, h):
    host = urlparse(url).netloc.replace("www.", "")
    if "amazon." in host:
        if "captcha" in h.lower() or len(h) < 20000:
            return "bloqueado", [], "amazon captcha/pagina curta"
        if re.search(r'id="outOfStock"|Não disponível|Atualmente indisponível', h):
            return "indisponivel", [], ""
        m = re.search(r'id="corePrice(?:Display_desktop)?_feature_div".*?a-offscreen">\s*([^<]+)', h, re.S) or \
            re.search(r'id="apex_desktop".*?a-offscreen">\s*([^<]+)', h, re.S)
        if not m:
            return "sem_preco", [], ""
        p = C.brl(re.sub(r"[^\d.,]", "", m.group(1)))
        s = re.search(r'id="sellerProfileTriggerId"[^>]*>([^<]+)', h)
        s2 = re.search(r'offer-display-feature-text-message">\s*([^<]+)', h)
        seller = (s or s2).group(1).strip() if (s or s2) else "Amazon"
        return "ok", [{"preco": p, "vendedor": seller, "url": url}], ""
    offers = []
    for b in re.findall(r'<script[^>]*application/ld\+json[^>]*>(.*?)</script>', h, re.S):
        try:
            walk_offers(json.loads(b), offers)
        except json.JSONDecodeError:
            continue
    res, seen = [], set()
    for o in offers:
        p = C.to_float(o.get("price"))
        if not p or p < 5:
            continue
        av = str(o.get("availability", ""))
        if "OutOfStock" in av or "Discontinued" in av:
            continue
        v = seller_of(o, host)
        if "achapromo" in host:
            v = f"{v} (via AchaPromo)"
        k = (round(p, 2), v)
        if k in seen:
            continue
        seen.add(k)
        res.append({"preco": p, "vendedor": v, "url": o.get("url") or url, "nome": (o.get("name") or "")[:120]})
    if not res:
        return ("indisponivel" if "OutOfStock" in h[:400000] else "sem_preco"), [], ""
    return "ok", res, ""


def fetch(job):
    p, url = job
    sess = requests.Session()
    err, status, offers = "", "erro", []
    for attempt in range(2):
        try:
            if cffi and "amazon." in url:
                r = cffi.get(url, impersonate="chrome", timeout=30)
            else:
                r = sess.get(url, headers=C.HEADERS, timeout=25)
            if r.status_code != 200:
                status, err = f"http_{r.status_code}", ""
                if r.status_code in (403, 429, 503) and attempt == 0:
                    time.sleep(2)
                    continue
                break
            status, offers, err = parse(url, r.text)
            if status == "bloqueado" and attempt == 0:
                time.sleep(2)
                continue
            break
        except Exception as e:  # rede/timeout/cffi
            status, err = "erro", type(e).__name__
    return p, url, status, offers, err


def main():
    prods = C.load_products()
    jobs = [(p, u) for p in prods for u in p["urls"]]
    with ThreadPoolExecutor(max_workers=12) as ex:
        results = list(ex.map(fetch, jobs))
    stamp = C.ts()
    rows, cands = [], []
    alerts = C.read_alert_log(72)
    emitted = C.load_json(EMITTED, {})
    ok_models, fail_models = set(), set()
    for p, url, status, offers, err in results:
        fonte = urlparse(url).netloc.replace("www.", "")
        best = min(offers, key=lambda o: o["preco"]) if offers else None
        rows.append({"data_hora": stamp, "produto_id": p["id"], "modelo": p["modelo"], "fonte": fonte, "status": status,
                     "preco_min": f"{best['preco']:.2f}" if best else "", "vendedor_min": best["vendedor"] if best else "",
                     "n_ofertas": len(offers), "avisar_ate": p["avisar_ate"], "url": url, "erro": err})
        (ok_models if status == "ok" else fail_models).add(p["id"])
        if status != "ok":
            C.log("price_scan", f"FALHA {p['id']} {fonte} {status} {err} {url}")
        for o in offers:
            if p["avisar_ate"] is None or o["preco"] > p["avisar_ate"]:
                continue
            key = f"{p['id']}|{o['vendedor']}"
            prev = emitted.get(key)
            if prev is not None and o["preco"] >= prev - 0.01:
                continue  # ja emitido a esse preco ou menor
            if C.already_alerted(alerts, links=[o["url"]], product=p, price=o["preco"]):
                emitted[key] = o["preco"]
                continue
            emitted[key] = o["preco"]
            cands.append({"ts": stamp, "tipo": "preco", "produto_id": p["id"], "modelo": p["modelo"],
                          "preco": o["preco"], "vendedor": o["vendedor"], "fonte": fonte, "url": o["url"],
                          "pagina": url, "alvo": p["alvo"], "menor_historico": p["menor"], "avisar_ate": p["avisar_ate"],
                          "regra": "<=alvo" if p["alvo"] and o["preco"] <= p["alvo"] else "<=menor+3%/teto extra",
                          "nota": p.get("nota", ""), "anuncio": o.get("nome", "")})
    new_file = not os.path.exists(OUT_CSV)
    with open(OUT_CSV, "a", newline="") as f:
        w = csv.DictWriter(f, fieldnames=FIELDS)
        if new_file:
            w.writeheader()
        w.writerows(rows)
    C.append_locked(OUT_CAND, [json.dumps(c, ensure_ascii=False) + "\n" for c in cands])
    C.save_json(EMITTED, emitted)
    ok_src = sum(1 for r in rows if r["status"] == "ok")
    summary = (f"fontes {ok_src}/{len(rows)} ok | modelos com >=1 preco: {len(ok_models)}/{len(prods)} | "
               f"sem nenhuma fonte ok: {sorted(set(p['id'] for p in prods) - ok_models)} | candidatos novos: {len(cands)}")
    C.log("price_scan", summary)
    if "-v" in sys.argv:
        print(summary)
        for r in rows:
            print(f"  {r['status']:<12} {r['produto_id']:<26} {r['fonte']:<20} {r['preco_min']:>9} {r['vendedor_min'][:28]:<28} teto {r['avisar_ate']}")
        for c in cands:
            print("  CAND", json.dumps(c, ensure_ascii=False)[:300])


if __name__ == "__main__":
    main()
