# SPDX-License-Identifier: Apache-2.0
# A radio board for the hub, on a SixG301 Explorer Kit as it is. craftcore: https://github.com/hardcraft-ai/craftcore
#   cmake -S . -B build -G Ninja -DCRAFTCORE_PATH=~/craftcore -DCMAKE_TOOLCHAIN_FILE=~/craftcore/fw-efr32/toolchain.cmake
#   ninja -C build          -> build/hubradio.bin      (-DCRAFT_RAM_RUN=ON: to try it from RAM, without writing the flash)
cmake_minimum_required(VERSION 3.24)
project(hubradio C)

set(CRAFTCORE_PATH "" CACHE PATH "craftcore")
set(CRAFT_CHIP "simg301m104lil" CACHE STRING "the part")
# the example source needs no radio library; a radio of your own brings its own
set(CRAFT_RADIO154 OFF CACHE BOOL "craftcore's ++radio")
include(${CRAFTCORE_PATH}/fw-efr32/craftcore.cmake)

# programs to change between: `steady` a value a second, `smooth` four a second, evened out, `silent` never says hello, so the hub
# writes the one before it back
set(FW_VERSION 1.0 CACHE STRING "what the program calls itself")
set(VARIANT steady CACHE STRING "steady, smooth or silent")

add_executable(hubradio main.c source_chip.c)
target_compile_definitions(hubradio PRIVATE VARIANT_${VARIANT}=1)
craft_firmware(hubradio VERSION ${FW_VERSION})
