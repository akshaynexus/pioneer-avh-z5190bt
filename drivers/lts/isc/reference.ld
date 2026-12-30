ENTRY(isc_send)
SECTIONS {
 .text 0x100000 : { *(.text) }
 .bss 0x200000 : { *(.bss) }
 /DISCARD/ : { *(.ARM.exidx*) }
}
_raw_spin_lock_irqsave = 0x1f0000;
_raw_spin_unlock_irqrestore = 0x1f0000;
