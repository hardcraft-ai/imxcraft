/* SPDX-License-Identifier: Apache-2.0 */
/* i.MX 7: the core fetches its first stack pointer and address from OCRAM_S, which it sees at 0; the program lives in the core's own memory (TCM) */
ENTRY(start)
MEMORY
{
  BOOT (r)  : ORIGIN = 0, LENGTH = 8
  CODE (rx) : ORIGIN = 0x1fff8000, LENGTH = 32K
  DATA (rw) : ORIGIN = 0x20000000, LENGTH = 32K
}
PHDRS { boot PT_LOAD; code PT_LOAD; data PT_LOAD; }
SECTIONS
{
  .boot : { KEEP(*(.boot)) } > BOOT :boot
  .text : { KEEP(*(.vectors)) *(.text* .rodata*) } > CODE :code
  .resource_table : { KEEP(*(.resource_table)) } > DATA :data
  .data : { *(.data*) } > DATA :data
  .bss (NOLOAD) : { bss_start = .; *(.bss* COMMON) . = ALIGN(4); bss_end = .; } > DATA
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment) }
  stack_top = ORIGIN(DATA) + LENGTH(DATA);
}
