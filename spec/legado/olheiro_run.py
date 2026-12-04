#!/usr/bin/env python3
"""Olheiro Preços BF — rodada de teste (curl only)."""
from __future__ import annotations

import csv
import fcntl
import json
import os
import re
import subprocess
import html as HTML
import urllib.parse
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime
from zoneinfo import ZoneInfo

TZ = ZoneInfo("America/Sao_Paulo")
NOW = datetime.now(TZ)
NOW_STR = NOW.strftime("%Y-%m-%d %H:%M")
UA = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36"
)
OUT_CSV = "/workspace/compras/bf/precos_olheiro.csv"
ALERT_LOG = "/workspace/compras/bf/alertas_enviados.log"
CACHE_DIR = "/tmp/olheiro_bodies"
os.makedirs(CACHE_DIR, exist_ok=True)

# ---------------------------------------------------------------------------
# Models
# ---------------------------------------------------------------------------
# match: callable(name, url) -> bool  OR tuple of required tokens
MODELS = [
    {
        "modelo": "Samsung M75H 65 Mini LED (UN65M75HAGXZD)",
        "alvo": 3500.0,
        "hist": 3495.91,
        "avisar": None,
        "queries": ["UN65M75HAGXZD", "Samsung M75H 65"],
        "tokens": [["m75h", "65"], ["un65m75h"]],
        "exclude": ["75m75h", "un75m75", "55m75", "un55m75"],
        "zoom": [
            "https://www.zoom.com.br/tv/smart-tv-mini-led-65-samsung-4k-hdr-m75h-un65m75hagxzd"
        ],
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-samsung-65-polegadas-4k-mini-led-m75h/3fd3780b-ef24-4e0d-a685-eddc705784cb"
        ],
        "amazon": [],
    },
    {
        "modelo": "TCL C7K 65 QD-Mini LED",
        "alvo": 3500.0,
        "hist": 3490.0,
        "avisar": 4000.0,
        "queries": ["65C7K", "TCL C7K 65"],
        "tokens": [["65c7k"], ["c7k", "65"]],
        "exclude": ["c7l", "55c7k", "75c7k", "c6k"],
        "zoom": ["https://www.zoom.com.br/tv/smart-tv-qd-mini-led-65-tcl-4k-65c7k"],
        "acha": [],
        "amazon": [],
    },
    {
        "modelo": "TCL C7L 65 SQD-Mini LED (65C7L)",
        "alvo": 4500.0,
        "hist": 5431.67,
        "avisar": 5000.0,  # teto Matheus; forte <=4000 covered by alvo/avisar logic (use 5000)
        "queries": ["65C7L", "TCL C7L 65"],
        "tokens": [["65c7l"], ["c7l", "65"]],
        "exclude": ["c7k", "55c7l", "75c7l"],
        "zoom": ["https://www.zoom.com.br/tv/smart-tv-mini-led-65-tcl-4k-hdr-65c7l"],
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-tcl-65-polegadas-sqd-mini-led-4k-c7l-wifi-bluetooth-google-tv-hdr10-ultra-slim-65c7l/4b775356-2954-4059-b53c-6bb99dd4790f"
        ],
        "amazon": [],
    },
    {
        "modelo": "TCL P7L 65 (65P7L)",
        "alvo": 3200.0,
        "hist": 3254.76,
        "avisar": None,
        "queries": ["65P7L", "TCL P7L 65"],
        "tokens": [["65p7l"], ["p7l", "65"]],
        "exclude": ["p7k", "55p7l", "75p7l"],
        "zoom": [
            "https://www.zoom.com.br/tv/smart-tv-qled-65-tcl-4k-p7l",
            "https://www.zoom.com.br/tv/smart-tv-qled-65-tcl-4k-65p7l",
        ],
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-4k-tcl-advanced-qled-65-polegadas-com-processador-aipq-dolby-vision-hdr10-e-wi-fi-65p7l/ecd82ddb-b32f-4044-89f7-d66db8401431"
        ],
        "amazon": [],
    },
    {
        "modelo": "TCL C6K 65",
        "alvo": 3100.0,
        "hist": 3099.98,
        "avisar": None,
        "queries": ["65C6K", "TCL C6K 65"],
        "tokens": [["65c6k"], ["c6k", "65"]],
        "exclude": ["c6l", "55c6k", "75c6k", "c7k"],
        "zoom": ["https://www.zoom.com.br/tv/smart-tv-qd-mini-led-65-tcl-4k-65c6k"],
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-tcl-65-polegadas-qled-mini-led-4k-c6k-wifi-bluetooth-google-tv-4-hdmi-144hz-hdr10-65c6k/7e94b854-a626-4a0e-9972-b0e38bef03e4"
        ],
        "amazon": [],
    },
    {
        "modelo": "LG QNED80 65",
        "alvo": 4200.0,
        "hist": 4274.05,
        "avisar": None,
        "queries": ["65QNED80", "LG 65QNED80"],
        "tokens": [["65qned80"], ["qned80", "65"]],
        "exclude": ["qned82", "qned70", "55qned", "75qned"],
        "zoom": [],
        "zoom_search": "lg 65qned80",
        "acha": [],
        "amazon": [],
    },
    {
        "modelo": "LG OLED B5 65 (OLED65B5PSA)",
        "alvo": 5500.0,
        "hist": 5992.86,
        "avisar": 5000.0,
        "queries": ["OLED65B5PSA", "LG OLED B5 65"],
        "tokens": [["oled65b5"], ["b5psa"], ["oled", "b5", "65"]],
        "exclude": ["c5", "g5", "c4", "b4", "55oled", "77oled", "oled55", "oled77"],
        "zoom": ["https://www.zoom.com.br/tv/smart-tv-oled-65-lg-4k-oled65b5psa"],
        "acha": [],
        "amazon": [],
    },
    {
        "modelo": "LG QNED70 65 (65QNED70)",
        "alvo": 3400.0,
        "hist": 3377.32,
        "avisar": None,
        "queries": ["65QNED70", "LG 65QNED70"],
        "tokens": [["65qned70"], ["qned70", "65"]],
        "exclude": ["qned80", "qned82", "55qned", "75qned"],
        "zoom": [],
        "zoom_search": "65QNED70",
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-lg-qned-mini-led-ai-4k-qned70-65-polegadas-2026/5e653bdb-2053-4c85-a02e-2cc2f11d09be"
        ],
        "amazon": [],
    },
    {
        "modelo": "Hisense U6Q 65 (65U6QV)",
        "alvo": 3800.0,
        "hist": 3816.0,
        "avisar": None,
        "queries": ["65U6QV", "Hisense U6Q 65"],
        "tokens": [["65u6qv"], ["u6qv"], ["u6q", "65"]],
        "exclude": ["u7q", "u8q", "55u6", "75u6", "u6n"],
        "zoom": [],
        "zoom_search": "65U6QV",
        "acha": [
            "https://achapromo.com.br/produto/smart-tv-hisense-de-65-polegadas-vidaa-65u6qv-uled-4k/21a6d684-9f2e-4473-93bf-1b3e72f14341"
        ],
        "amazon": [],
    },
    {
        "modelo": "Lorenzetti Duo Shower Quadra Turbo Eletronico 7500W 220V (7511049)",
        "alvo": 380.0,
        "hist": 379.05,
        "avisar": None,
        "queries": ["7511049", "Duo Shower Quadra Turbo 220V 7511049"],
        "tokens": [["7511049"], ["duo", "shower", "quadra", "turbo"]],
        "exclude": ["7510528", "advanced", "top jet", "127v", "110v"],
        "zoom": [],
        "zoom_search": "Duo Shower Quadra Turbo 7511049",
        "acha": [],
        "amazon": ["B076PKSWX1"],
    },
    {
        "modelo": "Lorenzetti Advanced Turbo Eletronica 220V (7510528)",
        "alvo": 320.0,
        "hist": 336.98,
        "avisar": None,
        "queries": ["7510528", "Lorenzetti Advanced Turbo Eletronica 220V"],
        "tokens": [["7510528"], ["advanced", "turbo", "eletronica"], ["advanced", "turbo", "eletrônica"]],
        "exclude": ["7511049", "duo shower", "top jet", "127v"],
        "zoom": [],
        "zoom_search": "Lorenzetti Advanced Turbo 7510528",
        "acha": [],
        "amazon": [],
        "magalu_search": "lorenzetti turbo eletronica 220v",
    },
    {
        "modelo": "Meia ProSocks UltraGrip 1 par avulso (original)",
        "alvo": 45.0,
        "hist": 51.90,
        "avisar": 45.0,
        "queries": ["ProSocks UltraGrip"],
        "tokens": [["prosocks", "ultragrip"], ["prosocks"]],
        "exclude": ["kit", "meiao", "meião", "3 pares", "pack 3", "2 pares"],
        "zoom": [],
        "zoom_search": "ProSocks UltraGrip",
        "acha": [],
        "amazon": ["B08JTZJJ41"],
    },
    {
        "modelo": "Barra de porta pressao Corength/Domyos 65-95 cm",
        "alvo": 240.0,
        "hist": 256.49,
        "avisar": 240.0,
        "queries": ["barra elevacao Corength 65 95", "barra de porta Domyos 65-95"],
        "tokens": [["corength"], ["domyos", "barra"], ["8588490"]],
        "exclude": ["5 em 1", "parafuso", "wall"],
        "zoom": [],
        "zoom_search": "barra elevacao porta Corength 65 95",
        "acha": [],
        "amazon": [],
        "direct": [
            "https://www.decathlon.com.br/barra-de-elevacao-porta-ajustavel-65cm-a-95cm-musculacao-domyos-cinza-8588490-corength/p"
        ],
    },
    {
        "modelo": "Kit elasticos Bravus Ultra Forte + Super Forte",
        "alvo": 210.0,
        "hist": 265.91,
        "avisar": None,
        "queries": ["Bravus kit Ultra Forte Super Forte"],
        "tokens": [["bravus", "ultra", "forte"], ["bravus", "super bands"]],
        "exclude": ["liveup"],
        "zoom": [],
        "zoom_search": "Bravus kit elastico Ultra Forte Super Forte",
        "acha": [],
        "amazon": [],
        "direct": [
            "https://www.bravusport.com.br/cross-training-e-musculacao/bands/kit-super-bands-pesadas-ultra-forte-azul-super-forte-verde-elastico-extensor-treino-bravus"
        ],
    },
    {
        "modelo": "Cargas Gillette Mach3 (Sensitive/comum/Carbono) pack 16",
        "alvo": 80.0,
        "hist": 76.92,
        "avisar": 80.0,
        "queries": ["Gillette Mach3 Sensitive 16", "Mach3 16 cargas"],
        "tokens": [["mach3", "16"], ["mach3", "dezesseis"]],
        "exclude": ["mach 3 turbo", "fusion", "pack 4", "pack 8", "4 unidades", "8 unidades", "12 unidades"],
        "zoom": [],
        "zoom_search": "Gillette Mach3 16 cargas",
        "acha": [],
        "amazon": ["B07GMCX5S4"],
    },
]

TRUSTED_SELLERS = [
    "amazon",
    "amazon.com.br",
    "magazine luiza",
    "magalu",
    "magazine luiza loja oficial",
    "casas bahia",
    "ponto frio",
    "extra",
    "kabum",
    "ka bu m",
    "fast shop",
    "fastshop",
    "decathlon",
    "bravus",
    "bravus sport",
    "webcontinental",
    "lojas colombo",
    "colombo",
    "samsung",
    "tcl",
    "lg",
    "lorenzetti",
    "gillette",
    "procter",
    "mercado livre",
    "loja oficial",
]


def norm(s):
    return (s or "").lower().replace("á", "a").replace("é", "e").replace("í", "i").replace(
        "ó", "o"
    ).replace("ú", "u").replace("ã", "a").replace("õ", "o").replace("ç", "c")


def is_trusted(seller: str, loja: str) -> bool:
    t = norm(f"{seller} {loja}")
    if not t.strip():
        return False
    # marketplace 3p without a known retailer name
    for s in TRUSTED_SELLERS:
        if s in t:
            return True
    if "oficial" in t or "vendido pela amazon" in t or "vendida pela amazon" in t:
        return True
    return False


def match_model(model, title, url=""):
    text = norm(f"{title} {url}")
    if not text.strip():
        return False
    for ex in model.get("exclude") or []:
        if norm(ex) in text:
            # allow exclude only if it's a strong mismatch; for pack sizes be careful
            return False
    for group in model["tokens"]:
        if all(norm(tok) in text for tok in group):
            return True
    return False


def parse_price(val):
    if val is None:
        return None
    if isinstance(val, (int, float)):
        v = float(val)
        # AchaPromo cents (e.g. 625405)
        if v >= 10000 and v == int(v):
            # could be reais already for TVs (e.g. 6254) or cents
            # if it's like 625405, treat as cents
            if v >= 100000:
                v = v / 100.0
        return round(v, 2)
    s = str(val).strip()
    s = s.replace("R$", "").replace("\xa0", " ").strip()
    s = re.sub(r"[^\d,.-]", "", s)
    if not s:
        return None
    if "," in s and "." in s:
        if s.rfind(",") > s.rfind("."):
            s = s.replace(".", "").replace(",", ".")
        else:
            s = s.replace(",", "")
    elif "," in s:
        s = s.replace(".", "").replace(",", ".")
    try:
        return round(float(s), 2)
    except ValueError:
        return None


# ---------------------------------------------------------------------------
# HTTP
# ---------------------------------------------------------------------------
def curl_get(url, timeout=20, extra=None):
    cmd = [
        "curl",
        "-sL",
        "--compressed",
        "--max-time",
        str(timeout),
        "-A",
        UA,
        "-H",
        "Accept-Language: pt-BR,pt;q=0.9,en;q=0.8",
        "-H",
        "Accept: text/html,application/json,application/xhtml+xml,*/*;q=0.8",
        "-w",
        "\n__CURL_HTTP_CODE__:%{http_code}",
        url,
    ]
    if extra:
        cmd[1:1] = extra  # after curl
        # actually insert after program name
        cmd = ["curl"] + extra + cmd[1:]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, errors="ignore", timeout=timeout + 5)
        body = r.stdout
        code = 0
        m = re.search(r"\n__CURL_HTTP_CODE__:(\d+)\s*$", body)
        if m:
            code = int(m.group(1))
            body = body[: m.start()]
        return code, body, url
    except Exception as e:
        return 0, f"ERR:{e}", url


def next_data(html):
    m = re.search(r'<script id="__NEXT_DATA__"[^>]*>(.*?)</script>', html, re.S)
    if not m:
        return None
    try:
        return json.loads(m.group(1))
    except json.JSONDecodeError:
        return None


# ---------------------------------------------------------------------------
# Parsers -> list of dicts {modelo_hint, loja, preco, vendedor, link, title, source}
# ---------------------------------------------------------------------------
def zoom_offers_from_state(state, page_url, source_name="Zoom"):
    out = []
    offers = (state or {}).get("offers") or {}
    ol = offers.get("offerList") or []
    bo = offers.get("bestOffer")
    seen = set()
    items = list(ol)
    if bo and not ol:
        items = [bo]
    # product name
    prod = ((state.get("products") or {}).get("product") or {}).get("product") or {}
    pname = prod.get("name") or ""
    for o in items:
        price = parse_price(o.get("price"))
        seller = o.get("sellerName") or o.get("merchantName") or ""
        title = o.get("name") or pname
        key = (seller, price, title)
        if price is None or key in seen:
            continue
        seen.add(key)
        out.append(
            {
                "loja": seller or source_name,
                "preco": price,
                "vendedor": seller,
                "link": page_url,
                "title": title,
                "source": source_name,
                "marketplace": bool(o.get("sellerIsMarketplace")),
            }
        )
    return out


def parse_zoom_product(html, url, source="Zoom"):
    d = next_data(html)
    if not d:
        return []
    state = d.get("props", {}).get("initialReduxState") or {}
    return zoom_offers_from_state(state, url, source)


def parse_zoom_search(html, source="Zoom"):
    d = next_data(html)
    if not d:
        return []
    state = d.get("props", {}).get("initialReduxState") or {}
    hits = ((state.get("hits") or {}).get("hits")) or []
    domain = "www.zoom.com.br" if source == "Zoom" else "www.buscape.com.br"
    out = []
    for h in hits:
        if h.get("type") and h.get("type") != "product":
            continue
        name = h.get("name") or ""
        path = h.get("url") or ""
        link = f"https://{domain}{path}" if path.startswith("/") else (path or "")
        bo = h.get("bestOffer") or {}
        price = parse_price(h.get("price") or bo.get("price"))
        seller = bo.get("merchantName") or bo.get("sellerName") or ""
        if price is None:
            continue
        out.append(
            {
                "loja": seller or source,
                "preco": price,
                "vendedor": seller,
                "link": link,
                "title": name,
                "source": source + " search",
                "product_url": link,
            }
        )
    return out


def parse_achapromo(html, url):
    d = next_data(html)
    out = []
    if d:
        prod = (d.get("props") or {}).get("pageProps") or {}
        prod = prod.get("product") or {}
        if prod:
            price = prod.get("price")
            # cents
            if isinstance(price, (int, float)) and price >= 1000:
                # 625405 -> 6254.05; 4990 -> 49.90? TVs are large. If price is int >= 1000, /100
                price = price / 100.0
            price = parse_price(price)
            store = (prod.get("store") or {})
            store_name = store.get("title") if isinstance(store, dict) else (store or "")
            title = prod.get("title") or ""
            link = prod.get("url") or url
            if price:
                out.append(
                    {
                        "loja": store_name or "AchaPromo",
                        "preco": price,
                        "vendedor": store_name,
                        "link": url,
                        "title": title,
                        "source": "AchaPromo",
                    }
                )
    return out


def parse_amazon_dp(html, url):
    if not html or "validateCaptcha" in html or ("captcha" in html.lower() and "productTitle" not in html and len(html) < 50000):
        if "productTitle" not in html:
            return [], "captcha/block" if "captcha" in html.lower() else "no-title"
    t = re.search(r'id="productTitle"[^>]*>(.*?)</span>', html, re.S)
    title = HTML.unescape(re.sub("<[^>]+>", "", t.group(1))).strip() if t else ""
    price = None
    m = re.search(r'id="corePrice(?:Display_desktop)?_feature_div".*?a-offscreen">([^<]+)', html, re.S)
    if m:
        price = parse_price(m.group(1))
    if price is None:
        m = re.search(r'"priceAmount"\s*:\s*([0-9.]+)', html)
        if m:
            price = parse_price(m.group(1))
    if price is None:
        m = re.search(r'displayPrice"\s*:\s*"?(R\$[^"\\]+)', html)
        if m:
            price = parse_price(m.group(1))
    seller = ""
    m = re.search(r'offer-display-feature-text-message">([^<]+)', html)
    if m:
        seller = m.group(1).strip()
    if not seller:
        m = re.search(r'id="sellerProfileTriggerId"[^>]*>([^<]+)', html)
        if m:
            seller = m.group(1).strip()
    avail = ""
    m = re.search(r'id="availability".*?<span[^>]*>\s*([^<]+)', html, re.S)
    if m:
        avail = m.group(1).strip()
    if price is None:
        return [], f"sem preco ({avail or 'n/d'})"
    loja = "Amazon"
    return (
        [
            {
                "loja": loja,
                "preco": price,
                "vendedor": seller or "Amazon",
                "link": url,
                "title": title,
                "source": "Amazon",
                "avail": avail,
            }
        ],
        None,
    )


def parse_amazon_search(html):
    out = []
    if "productTitle" not in html and "s-search-result" not in html and "data-asin" not in html:
        return out
    parts = re.split(r'data-component-type="s-search-result"', html)
    for blk in parts[1:]:
        a = re.search(r"/dp/([A-Z0-9]{10})", blk)
        t = re.search(r"<h2[^>]*>.*?<span[^>]*>(.*?)</span>", blk, re.S)
        p = re.search(r'a-offscreen">([^<]+)', blk)
        if not (a and p):
            continue
        title = HTML.unescape(re.sub("<[^>]+>", "", t.group(1))).strip() if t else ""
        price = parse_price(p.group(1))
        if not price:
            continue
        asin = a.group(1)
        out.append(
            {
                "loja": "Amazon",
                "preco": price,
                "vendedor": "Amazon",  # unknown from search; treat cautiously
                "link": f"https://www.amazon.com.br/dp/{asin}",
                "title": title,
                "source": "Amazon search",
                "asin": asin,
            }
        )
    return out


def parse_kabum_search(html):
    d = next_data(html)
    out = []
    if not d:
        return out
    try:
        items = d["props"]["pageProps"]["data"]["catalogServer"]["data"]
    except (KeyError, TypeError):
        return out
    for it in items or []:
        name = it.get("name") or ""
        code = it.get("code")
        friendly = it.get("friendlyName") or ""
        seller = it.get("sellerName") or "KaBuM"
        # pix / discounted
        price = it.get("priceWithDiscount") or it.get("price") or it.get("priceMarketplace")
        price = parse_price(price)
        if not price or not it.get("available", True):
            # still record if available flag missing but price present
            if not price:
                continue
        link = f"https://www.kabum.com.br/produto/{code}/{friendly}" if code else ""
        out.append(
            {
                "loja": "KaBuM",
                "preco": price,
                "vendedor": seller,
                "link": link,
                "title": name,
                "source": "KaBuM",
            }
        )
    return out


def parse_decathlon(html, url):
    out = []
    for m in re.finditer(r'<script[^>]*type="application/ld\+json"[^>]*>(.*?)</script>', html, re.S):
        try:
            d = json.loads(m.group(1))
        except Exception:
            continue
        items = d if isinstance(d, list) else [d]
        stack = list(items)
        while stack:
            o = stack.pop()
            if isinstance(o, dict):
                if o.get("@type") in ("Offer",) and o.get("price"):
                    price = parse_price(o.get("price"))
                    title = ""
                    if price:
                        out.append(
                            {
                                "loja": "Decathlon",
                                "preco": price,
                                "vendedor": "Decathlon",
                                "link": url,
                                "title": "Barra de Elevação Ajustável Musculação Corength Preto",
                                "source": "Decathlon",
                            }
                        )
                for v in o.values():
                    if isinstance(v, (dict, list)):
                        stack.append(v)
            elif isinstance(o, list):
                stack.extend(o)
    # unique
    uniq = []
    seen = set()
    for r in out:
        k = (r["preco"], r["loja"])
        if k not in seen:
            seen.add(k)
            uniq.append(r)
    return uniq


def parse_bravus(html, url):
    out = []
    title = "Kit Super Bands Pesadas: Ultra Forte Azul + Super Forte Verde"
    m = re.search(r"<title>([^<]+)", html)
    if m:
        title = HTML.unescape(m.group(1)).split(" - ")[0].strip()
    # prefer à vista / pix
    price = None
    m = re.search(r"class='preco-avista precoAvista'>R\$\s*<span>\s*<span>\s*(\d+)<span>,<span>(\d+)", html)
    if m:
        price = parse_price(f"{m.group(1)},{m.group(2)}")
    if price is None:
        m = re.search(r"installment\.amount\"\s*:\s*\"([0-9.]+)\"", html)
        # dataLayer 1x amount is à vista
        # better: look for 1 month installment
        ms = re.findall(
            r'"installment\.months"\s*:\s*"1".*?"installment\.amount"\s*:\s*"([0-9.]+)"',
            html,
            re.S,
        )
        if ms:
            price = parse_price(ms[0])
    if price is None:
        m = re.search(r'id="preco_atual"\s+value="([^"]+)"', html)
        if m:
            price = parse_price(m.group(1))
    if price is None:
        return out
    out.append(
        {
            "loja": "Bravus",
            "preco": price,
            "vendedor": "Bravus Sport",
            "link": url,
            "title": title,
            "source": "Bravus",
        }
    )
    return out


def parse_casasbahia_maybe(html, url):
    d = next_data(html)
    out = []
    if not d:
        return out
    # try to find product lists in initialState
    blob = json.dumps(d)

    def walk(o, path=""):
        found = []
        if isinstance(o, dict):
            name = o.get("name") or o.get("productName") or o.get("title")
            price = (
                o.get("price")
                or o.get("sellPrice")
                or o.get("salesPrice")
                or (o.get("priceInfo") or {}).get("price")
                if isinstance(o.get("priceInfo"), dict)
                else None
            )
            if name and price and isinstance(name, str) and len(name) > 8:
                p = parse_price(price if not isinstance(price, dict) else price.get("value") or price.get("price"))
                if p:
                    found.append((name, p, o.get("url") or o.get("link") or url))
            for v in o.values():
                if isinstance(v, (dict, list)) and len(found) < 40:
                    found.extend(walk(v))
        elif isinstance(o, list):
            for x in o[:30]:
                found.extend(walk(x))
        return found

    for name, p, link in walk(d)[:20]:
        out.append(
            {
                "loja": "Casas Bahia",
                "preco": p,
                "vendedor": "Casas Bahia",
                "link": link if isinstance(link, str) else url,
                "title": name,
                "source": "Casas Bahia",
            }
        )
    return out


# ---------------------------------------------------------------------------
# Job list
# ---------------------------------------------------------------------------
jobs = []  # (job_id, url, kind, extra)


def add_job(jid, url, kind, extra=None):
    jobs.append((jid, url, kind, extra or {}))


# Unique URLs to fetch
for i, model in enumerate(MODELS):
    mid = f"m{i:02d}"
    for u in model.get("zoom") or []:
        add_job(f"{mid}_zoom", u, "zoom_product", {"model": model, "source": "Zoom"})
        bu = u.replace("www.zoom.com.br", "www.buscape.com.br")
        add_job(f"{mid}_buscape", bu, "zoom_product", {"model": model, "source": "Buscapé"})
    qs = model.get("zoom_search") or model["queries"][0]
    add_job(
        f"{mid}_zoom_s",
        "https://www.zoom.com.br/search?q=" + urllib.parse.quote(qs),
        "zoom_search",
        {"model": model, "source": "Zoom"},
    )
    add_job(
        f"{mid}_buscape_s",
        "https://www.buscape.com.br/search?q=" + urllib.parse.quote(qs),
        "zoom_search",
        {"model": model, "source": "Buscapé"},
    )
    for u in model.get("acha") or []:
        add_job(f"{mid}_acha", u, "acha", {"model": model})
    for asin in model.get("amazon") or []:
        add_job(
            f"{mid}_amz",
            f"https://www.amazon.com.br/dp/{asin}",
            "amazon_dp",
            {"model": model, "asin": asin},
        )
    # Amazon search (first query)
    add_job(
        f"{mid}_amz_s",
        "https://www.amazon.com.br/s?k=" + urllib.parse.quote(model["queries"][0]),
        "amazon_search",
        {"model": model},
    )
    # Kabum search
    add_job(
        f"{mid}_kabum",
        "https://www.kabum.com.br/busca/" + urllib.parse.quote(model["queries"][0], safe=""),
        "kabum",
        {"model": model},
    )
    # Casas Bahia search page (may be empty; try anyway)
    add_job(
        f"{mid}_cb",
        "https://www.casasbahia.com.br/busca/" + urllib.parse.quote(model["queries"][0], safe=""),
        "casasbahia",
        {"model": model},
    )
    # Fast Shop attempts
    add_job(
        f"{mid}_fs",
        "https://www.fastshop.com.br/web/s?q=" + urllib.parse.quote(model["queries"][0]),
        "fastshop",
        {"model": model},
    )
    # ML lista (may redirect to verification)
    add_job(
        f"{mid}_ml",
        "https://lista.mercadolivre.com.br/" + urllib.parse.quote_plus(model["queries"][0]),
        "mercadolivre",
        {"model": model},
    )
    # Magalu search (likely 403)
    add_job(
        f"{mid}_magalu",
        "https://www.magazineluiza.com.br/busca/" + urllib.parse.quote(model["queries"][0]) + "/",
        "magalu",
        {"model": model},
    )
    for u in model.get("direct") or []:
        kind = "decathlon" if "decathlon" in u else ("bravus" if "bravus" in u else "direct")
        add_job(f"{mid}_direct", u, kind, {"model": model})

print(f"jobs={len(jobs)} models={len(MODELS)} start={NOW_STR}", flush=True)

# Dedup exact same URL+kind? Keep all, curl cache by URL
url_cache = {}


def fetch_job(job):
    jid, url, kind, extra = job
    if url in url_cache:
        code, body = url_cache[url]
    else:
        code, body, _ = curl_get(url)
        url_cache[url] = (code, body)
        # save for debug if useful
        safe = re.sub(r"[^a-zA-Z0-9._-]+", "_", jid)[:80]
        try:
            with open(os.path.join(CACHE_DIR, safe + ".meta"), "w") as f:
                f.write(f"{code} {len(body)} {url}\n")
        except Exception:
            pass
    return jid, url, kind, extra, code, body


readings = []  # assigned to model
failures = {}  # source issues
raw_by_model = {m["modelo"]: [] for m in MODELS}


def attach(model, recs, note_fail=None):
    if note_fail and not recs:
        failures.setdefault(model["modelo"], []).append(note_fail)
    for r in recs:
        if r.get("title") and not match_model(model, r.get("title", ""), r.get("link", "")):
            # if source is a dedicated product page we already trust, keep
            if r.get("source") in ("Decathlon", "Bravus", "AchaPromo", "Amazon") and r.get("source") != "Amazon search":
                pass
            elif r.get("source") in ("Zoom", "Buscapé") and "search" not in (r.get("source") or ""):
                # product page offers: already the right product
                pass
            else:
                continue
        r = dict(r)
        r["modelo"] = model["modelo"]
        raw_by_model[model["modelo"]].append(r)


# Run fetches in batches to avoid overloading, 20 workers
BATCH = 25
results_all = []
for i in range(0, len(jobs), BATCH):
    chunk = jobs[i : i + BATCH]
    with ThreadPoolExecutor(max_workers=20) as ex:
        futs = [ex.submit(fetch_job, j) for j in chunk]
        for fut in as_completed(futs):
            try:
                results_all.append(fut.result())
            except Exception as e:
                print("job err", e, flush=True)

print(f"fetched={len(results_all)}", flush=True)

# Parse
source_stats = {}
for jid, url, kind, extra, code, body in results_all:
    model = extra.get("model")
    source_stats[kind] = source_stats.get(kind, 0)
    if code != 200 or not body or body.startswith("ERR:"):
        source_stats[kind + "_fail"] = source_stats.get(kind + "_fail", 0) + 1
        if kind in ("amazon_dp", "decathlon", "bravus", "acha", "zoom_product"):
            failures.setdefault(model["modelo"], []).append(f"{kind} HTTP {code}")
        continue
    recs = []
    fail_note = None
    try:
        if kind == "zoom_product":
            recs = parse_zoom_product(body, url, extra.get("source", "Zoom"))
            if not recs:
                fail_note = f"{extra.get('source')} produto sem ofertas"
        elif kind == "zoom_search":
            recs = parse_zoom_search(body, extra.get("source", "Zoom"))
        elif kind == "acha":
            recs = parse_achapromo(body, url)
            if not recs:
                fail_note = "AchaPromo sem preco"
        elif kind == "amazon_dp":
            recs, fail_note = parse_amazon_dp(body, url)
        elif kind == "amazon_search":
            recs = parse_amazon_search(body)
        elif kind == "kabum":
            recs = parse_kabum_search(body)
        elif kind == "casasbahia":
            recs = parse_casasbahia_maybe(body, url)
        elif kind == "decathlon":
            recs = parse_decathlon(body, url)
            if not recs:
                fail_note = "Decathlon sem preco"
        elif kind == "bravus":
            recs = parse_bravus(body, url)
            if not recs:
                fail_note = "Bravus sem preco"
        elif kind in ("fastshop", "mercadolivre", "magalu"):
            # detect blocks
            low = body.lower()
            if "account-verification" in low or "captcha" in low or code == 403 or "não é possível acessar" in low:
                source_stats[kind + "_block"] = source_stats.get(kind + "_block", 0) + 1
            # try generic next/price parse for fastshop if any
            recs = []
        source_stats[kind] = source_stats.get(kind, 0) + (1 if recs else 0)
        if recs:
            source_stats[kind + "_recs"] = source_stats.get(kind + "_recs", 0) + len(recs)
        attach(model, recs, fail_note)
    except Exception as e:
        failures.setdefault(model["modelo"], []).append(f"{kind} parse: {e}")

print("source_stats", json.dumps(source_stats, ensure_ascii=False), flush=True)

# If Zoom search found product URLs we didn't fetch, fetch those product pages now
extra_jobs = []
seen_urls = {u for _, u, k, _, _, _ in results_all if k == "zoom_product"}
for modelo, recs in raw_by_model.items():
    model = next(m for m in MODELS if m["modelo"] == modelo)
    for r in recs:
        pu = r.get("product_url") or ""
        if r.get("source") in ("Zoom search", "Buscapé search") and pu and pu not in seen_urls:
            if match_model(model, r.get("title", ""), pu) or True:
                # only if title matches
                if match_model(model, r.get("title", ""), pu):
                    kind_src = "Zoom" if "zoom.com.br" in pu else "Buscapé"
                    extra_jobs.append(
                        (
                            "extra_" + modelo[:10],
                            pu,
                            "zoom_product",
                            {"model": model, "source": kind_src},
                        )
                    )
                    seen_urls.add(pu)

# dedup extra jobs by url
uniq = {}
for j in extra_jobs:
    uniq[j[1]] = j
extra_jobs = list(uniq.values())
print(f"extra product pages={len(extra_jobs)}", flush=True)
if extra_jobs:
    extra_res = []
    with ThreadPoolExecutor(max_workers=16) as ex:
        futs = [ex.submit(fetch_job, j) for j in extra_jobs]
        for fut in as_completed(futs):
            try:
                extra_res.append(fut.result())
            except Exception as e:
                print("extra err", e, flush=True)
    for jid, url, kind, extra, code, body in extra_res:
        model = extra.get("model")
        if code != 200 or not body:
            continue
        recs = parse_zoom_product(body, url, extra.get("source", "Zoom"))
        attach(model, recs)

# ---------------------------------------------------------------------------
# Dedup readings per modelo+loja+preco+link (keep best)
# ---------------------------------------------------------------------------
final_rows = []
for modelo, recs in raw_by_model.items():
    seen = set()
    for r in recs:
        preco = r.get("preco")
        if preco is None:
            continue
        loja = r.get("loja") or r.get("source") or ""
        vend = r.get("vendedor") or loja
        link = r.get("link") or ""
        key = (modelo, loja.lower(), round(float(preco), 2), link)
        if key in seen:
            continue
        seen.add(key)
        final_rows.append(
            {
                "data_hora": NOW_STR,
                "modelo": modelo,
                "loja": loja,
                "preco": f"{float(preco):.2f}",
                "vendedor": vend,
                "link": link,
                "source": r.get("source", ""),
                "title": r.get("title", ""),
                "marketplace": r.get("marketplace", False),
                "preco_f": float(preco),
            }
        )

# Write CSV with flock (create header if needed)
os.makedirs(os.path.dirname(OUT_CSV), exist_ok=True)
header = ["data_hora", "modelo", "loja", "preco", "vendedor", "link"]
need_header = (not os.path.exists(OUT_CSV)) or os.path.getsize(OUT_CSV) == 0
with open(OUT_CSV, "a", newline="", encoding="utf-8") as f:
    fcntl.flock(f, fcntl.LOCK_EX)
    try:
        w = csv.DictWriter(f, fieldnames=header, extrasaction="ignore")
        if need_header:
            w.writeheader()
        for row in final_rows:
            w.writerow(row)
        f.flush()
    finally:
        fcntl.flock(f, fcntl.LOCK_UN)

print(f"wrote {len(final_rows)} rows to {OUT_CSV}", flush=True)

# ---------------------------------------------------------------------------
# Deals
# ---------------------------------------------------------------------------
def threshold(model):
    vals = [model["alvo"], model["hist"] * 1.03]
    if model.get("avisar"):
        vals.append(model["avisar"])
    return max(vals)


# load existing alerts
existing = set()
if os.path.exists(ALERT_LOG):
    with open(ALERT_LOG, encoding="utf-8") as f:
        for line in f:
            existing.add(line.strip())

new_deals = []
alert_lines = []
for row in final_rows:
    model = next(m for m in MODELS if m["modelo"] == row["modelo"])
    price = row["preco_f"]
    thr = threshold(model)
    if price > thr + 0.009:
        continue
    if not is_trusted(row["vendedor"], row["loja"]):
        continue
    # dedupe key: modelo+loja+preço
    sig = f"{row['modelo']} | {row['loja']} | {row['preco']}"
    # also check log format
    already = False
    needle = f"{row['modelo']} | {row['loja']} | "
    # price variants
    for line in list(existing):
        if row["modelo"] in line and row["loja"] in line:
            # extract price
            if row["preco"] in line or f"R${row['preco']}" in line or f"R$ {row['preco']}" in line:
                already = True
                break
    if already:
        continue
    line = f"{NOW_STR} | Olheiro Preços BF | {row['modelo']} | {row['loja']} | {row['preco']} | {row['link']}"
    if line in existing:
        continue
    existing.add(line)
    alert_lines.append(line)
    new_deals.append({**row, "alvo": model["alvo"], "hist": model["hist"], "thr": thr, "avisar": model.get("avisar")})

if alert_lines:
    with open(ALERT_LOG, "a", encoding="utf-8") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        try:
            for line in alert_lines:
                f.write(line + "\n")
            f.flush()
        finally:
            fcntl.flock(f, fcntl.LOCK_UN)

# ---------------------------------------------------------------------------
# Report
# ---------------------------------------------------------------------------
read_models = []
failed_models = []
for m in MODELS:
    recs = [r for r in final_rows if r["modelo"] == m["modelo"]]
    if recs:
        cheapest = min(recs, key=lambda x: x["preco_f"])
        read_models.append((m["modelo"], len(recs), cheapest))
    else:
        why = "; ".join(failures.get(m["modelo"], [])[:4]) or "nenhuma loja retornou preco casado com o modelo"
        failed_models.append((m["modelo"], why))

print("\n======= REPORT =======")
print(f"lidos={len(read_models)}/15  falharam={len(failed_models)}")
for name, n, ch in read_models:
    print(f"OK  {name} | {n} leituras | menor {ch['preco_f']:.2f} @ {ch['loja']} ({ch['vendedor']}) src={ch['source']}")
for name, why in failed_models:
    print(f"FAIL {name} | {why}")
print(f"deals_novos={len(new_deals)}")
for d in new_deals:
    print(
        f"DEAL {d['modelo']} | R${d['preco_f']:.2f} | {d['loja']} | vend={d['vendedor']} | "
        f"alvo={d['alvo']:.0f} hist={d['hist']:.2f} thr={d['thr']:.2f} | {d['link']}"
    )

# dump per-model cheapest few for debug
print("\n======= ALL READINGS (compact) =======")
for m in MODELS:
    recs = sorted([r for r in final_rows if r["modelo"] == m["modelo"]], key=lambda x: x["preco_f"])
    print(f"-- {m['modelo']} ({len(recs)}) alvo={m['alvo']} hist={m['hist']} thr={threshold(m):.2f}")
    for r in recs[:8]:
        print(f"   {r['preco_f']:8.2f}  {r['loja'][:22]:22} vend={r['vendedor'][:22]:22} {r['source'][:16]} {r['link'][:80]}")

# write a summary json
summary = {
    "when": NOW_STR,
    "lidos": len(read_models),
    "falharam": [{"modelo": n, "why": w} for n, w in failed_models],
    "ok": [n for n, _, _ in read_models],
    "deals": [
        {
            "modelo": d["modelo"],
            "preco": d["preco_f"],
            "loja": d["loja"],
            "vendedor": d["vendedor"],
            "link": d["link"],
            "alvo": d["alvo"],
            "hist": d["hist"],
        }
        for d in new_deals
    ],
    "source_stats": source_stats,
    "n_rows": len(final_rows),
}
with open("/workspace/compras/bf/olheiro_teste_resumo.json", "w") as f:
    json.dump(summary, f, ensure_ascii=False, indent=2)
print("done", flush=True)
