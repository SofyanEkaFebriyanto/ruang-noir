#!/bin/sh
# Snapshot hub untuk diunggah ke Google Drive Sofyan.
# Pemakaian: backup.sh <db_path> <attachments_dir> <out_dir>
set -eu
DB="$1"
ATT="$2"
OUT="$3"
STAMP="$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"
sqlite3 "$DB" ".backup '$OUT/hub-$STAMP.db'"
tar -czf "$OUT/attachments-$STAMP.tar.gz" -C "$ATT" . 2>/dev/null || true
echo "$OUT/hub-$STAMP.db"
echo "$OUT/attachments-$STAMP.tar.gz"
