#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
node scripts/logo-lab/build.mjs
cc -Wall -O2 -s -Iwork/logo-lab scripts/logo-lab/main.c \
  -o "outputs/Iolit-Logo-Lab-linux-$(uname -m)" \
  $(pkg-config --cflags --libs webkit2gtk-4.1 gtk+-3.0)
