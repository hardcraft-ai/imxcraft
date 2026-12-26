#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# build.sh [OUT.elf] – needs arm-none-eabi-gcc (CROSS=prefix if it is not on PATH)
set -e
out=${1:-$PWD/m4.elf}; cd "$(dirname "$0")"
${CROSS:-arm-none-eabi-}gcc -mcpu=cortex-m4 -mthumb -Os -Wall -Wextra -Werror -ffreestanding -fno-tree-loop-distribute-patterns -nostdlib \
  -Wl,-T,m4.ld -Wl,--build-id=none -Wl,-z,max-page-size=4 main.c -lgcc -o "$out"
${CROSS:-arm-none-eabi-}size "$out"
