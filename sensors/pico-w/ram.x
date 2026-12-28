/* SPDX-License-Identifier: Apache-2.0 */
/* The program runs from RAM, where the boot loader (boot/) copies it: FLASH is only the linker's word for the place of code and
   constants. LENGTH is what a place in the flash holds. */
MEMORY {
    FLASH : ORIGIN = 0x20000000, LENGTH = 188K
    RAM   : ORIGIN = 0x2002F000, LENGTH = 76K
}
