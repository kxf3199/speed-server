#!/usr/bin/env bash
# 注入/清理 A 档、B 档网络条件（ADR-0001 §7.1）。
#
# A 档：100 Mbps / 30 ms RTT（判定门槛）
# B 档：10 Mbps / 100 ms RTT（仅参考）
#
# 用法（需 root 与 iproute2）：
#   sudo scripts/netem.sh apply a [iface]
#   sudo scripts/netem.sh apply b [iface]
#   sudo scripts/netem.sh show [iface]
#   sudo scripts/netem.sh clear [iface]
set -euo pipefail

ACTION="${1:-}"
PROFILE="${2:-a}"
IFACE="${3:-${SPEEDTEAM_NETEM_IFACE:-eth0}}"

if [[ "$ACTION" == "show" || "$ACTION" == "clear" ]]; then
  IFACE="${2:-${SPEEDTEAM_NETEM_IFACE:-eth0}}"
fi

usage() {
  echo "usage: $0 {apply a|b|show|clear} [iface]" >&2
  exit 2
}

require_tc() {
  if ! command -v tc >/dev/null 2>&1; then
    echo "error: tc 不存在，请先安装 iproute2" >&2
    exit 1
  fi
  if [[ "$(id -u)" -ne 0 ]]; then
    echo "error: 需要 root（sudo）修改 qdisc" >&2
    exit 1
  fi
}

case "$ACTION" in
  apply)
    require_tc
    case "$PROFILE" in
      a) RATE="100mbit"; DELAY="30ms" ;;
      b) RATE="10mbit"; DELAY="100ms" ;;
      *) usage ;;
    esac
    tc qdisc replace dev "$IFACE" root netem rate "$RATE" delay "$DELAY"
    echo "applied netem profile $PROFILE on $IFACE (rate=$RATE delay=$DELAY)"
    ;;
  clear)
    require_tc
    tc qdisc del dev "$IFACE" root 2>/dev/null || true
    echo "cleared netem on $IFACE"
    ;;
  show)
    require_tc
    tc qdisc show dev "$IFACE"
    ;;
  *)
    usage
    ;;
esac
