/* SPDX-License-Identifier: Apache-2.0 */
/* The last 4 kB of the flash are not the program's: they hold the label's address and key (provision.py). */
MEMORY {
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100 - 4K
    RAM   : ORIGIN = 0x20000000, LENGTH = 264K
}
