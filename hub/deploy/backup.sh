#!/bin/sh
# Snapshot hub untuk diunggah ke Google Drive Sofyan.
# Pemakaian: backup.sh <db_path> <attachments_dir> <out_dir>
# Opsional: set BACKUP_PASSPHRASE (min 12 karakter) agar snapshot terenkripsi AES-256-CBC PBKDF2.
set -eu
DB="$1"
ATT="$2"
OUT="$3"
STAMP="$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"
DB_OUT="$OUT/hub-$STAMP.db"
ATT_OUT="$OUT/attachments-$STAMP.tar.gz"
sqlite3 "$DB" ".backup '$DB_OUT'"
tar -czf "$ATT_OUT" -C "$ATT" . 2>/dev/null || true

if [ -n "${BACKUP_PASSPHRASE:-}" ]; then
  if [ "${#BACKUP_PASSPHRASE}" -lt 12 ]; then
    echo "BACKUP_PASSPHRASE minimal 12 karakter" >&2
    exit 1
  fi
  openssl enc -aes-256-cbc -pbkdf2 -salt -in "$DB_OUT" -out "$DB_OUT.enc" -pass env:BACKUP_PASSPHRASE
  rm -f "$DB_OUT"
  DB_OUT="$DB_OUT.enc"
  if [ -f "$ATT_OUT" ]; then
    openssl enc -aes-256-cbc -pbkdf2 -salt -in "$ATT_OUT" -out "$ATT_OUT.enc" -pass env:BACKUP_PASSPHRASE
    rm -f "$ATT_OUT"
    ATT_OUT="$ATT_OUT.enc"
  fi
fi

echo "$DB_OUT"
echo "$ATT_OUT"
