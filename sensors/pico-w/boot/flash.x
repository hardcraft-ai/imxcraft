/* SPDX-License-Identifier: Apache-2.0 */
/* The boot loader runs from the flash and keeps its own memory above the place where it puts the program. */
MEMORY {
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    FLASH : ORIGIN = 0x10000100, LENGTH = 60K - 0x100
    RAM   : ORIGIN = 0x2002F000, LENGTH = 76K
}
