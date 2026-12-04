"""Gera os sons do alerta (WAV 16 bits mono) em app/src-tauri/sons/. Sem arquivo de terceiros.
Uso: python scripts/gerar-sons.py"""
import math, struct, wave, pathlib

TAXA = 44100
DESTINO = pathlib.Path(__file__).resolve().parent.parent / "app" / "src-tauri" / "sons"


def nota(freq, dur, inicio, decaimento, volume=0.5, harmonicos=((1, 1.0), (2, 0.25), (3, 0.08))):
    amostras = []
    n = int(TAXA * dur)
    for i in range(n):
        t = i / TAXA
        ataque = min(1.0, t / 0.004)  # 4 ms, sem estalo
        env = ataque * math.exp(-t * decaimento)
        v = sum(a * math.sin(2 * math.pi * freq * h * t) for h, a in harmonicos)
        amostras.append(volume * env * v / sum(a for _, a in harmonicos))
    return inicio, amostras


def mixar(notas, dur):
    buf = [0.0] * int(TAXA * dur)
    for inicio, amostras in notas:
        o = int(TAXA * inicio)
        for i, a in enumerate(amostras):
            if o + i < len(buf):
                buf[o + i] += a
    pico = max(1e-9, max(abs(x) for x in buf))
    escala = min(1.0, 0.85 / pico)
    return [x * escala for x in buf]


def salvar(nome, buf):
    DESTINO.mkdir(parents=True, exist_ok=True)
    with wave.open(str(DESTINO / nome), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(TAXA)
        w.writeframes(b"".join(struct.pack("<h", int(x * 32767)) for x in buf))
    print(DESTINO / nome)


# "plim": duas notas subindo (Mi6 → Lá6), curtas e brilhantes
salvar("plim.wav", mixar([nota(1318.5, 0.35, 0.0, 9), nota(1760.0, 0.5, 0.11, 7)], 0.62))
# "sino": uma nota grave com harmônicos inarmônicos, decaimento longo
salvar("sino.wav", mixar([nota(880.0, 1.1, 0.0, 4, harmonicos=((1, 1.0), (2.76, 0.3), (5.4, 0.12)))], 1.1))
