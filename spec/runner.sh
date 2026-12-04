#!/usr/bin/env bash
# Agenda tg_scan (2 min) e price_scan (10 min) sem bot, ate 2026-11-28 23:59 (Sao Paulo).
# Uso: runner.sh ensure   -> sobe o loop se nao estiver rodando (idempotente; no-op se ja ativo)
#      runner.sh status | stop
# Sem cron no box -> loop nohup/setsid com pidfile + flock.
set -u
D="$(cd "$(dirname "$0")" && pwd)"; BF="$(dirname "$D")"
PIDF="$BF/state/runner.pid"; LOG="$BF/logs/runner.log"; LOCKD="$BF/state"
DEADLINE="$(TZ=America/Sao_Paulo date -d '2026-11-28 23:59:59' +%s)"
mkdir -p "$BF/state" "$BF/logs"
alive() { [ -s "$PIDF" ] && kill -0 "$(cat "$PIDF")" 2>/dev/null && grep -q "runner.sh" "/proc/$(cat "$PIDF")/cmdline" 2>/dev/null; }
case "${1:-ensure}" in
  ensure)
    exec 9>"$LOCKD/runner.setup.lock"; flock -n 9 || exit 0
    if alive; then exit 0; fi
    if [ "$(date +%s)" -ge "$DEADLINE" ]; then exit 0; fi
    setsid nohup bash "$D/runner.sh" _loop >>"$LOG" 2>&1 < /dev/null &
    echo $! > "$PIDF"
    echo "$(date '+%F %T') runner iniciado pid $!" >> "$LOG"
    ;;
  status) if alive; then echo "ativo pid $(cat "$PIDF")"; else echo "parado"; fi ;;
  stop) alive && kill "$(cat "$PIDF")"; rm -f "$PIDF"; echo "$(date '+%F %T') runner parado (stop)" >> "$LOG" ;;
  _loop)
    i=0
    while [ "$(date +%s)" -lt "$DEADLINE" ]; do
      flock -n "$LOCKD/tg_scan.lock" timeout 110 python3 "$D/tg_scan.py" >>"$BF/logs/tg_scan.err" 2>&1 &
      if [ $((i % 5)) -eq 0 ]; then
        flock -n "$LOCKD/price_scan.lock" timeout 280 python3 "$D/price_scan.py" >>"$BF/logs/price_scan.err" 2>&1 &
      fi
      i=$((i+1))
      sleep 120
    done
    echo "$(date '+%F %T') prazo 28/11 23:59 atingido, runner encerrado" >> "$LOG"
    rm -f "$PIDF"
    ;;
esac
