ENTRY(panasonic_udc_handle_ep0)
SECTIONS {
 .text 0x100000 : { *(.text) }
 .rodata 0x110000 : { *(.rodata) *(.rodata.str*) }
 .data 0x120000 : { *(.data) }
 .debug_nodes 0x130000 : { *(__verbose) }
 /DISCARD/ : { *(.ARM.exidx*) }
}
_raw_spin_lock_irqsave = 0x1f0000;
_raw_spin_unlock_irqrestore = 0x1f0000;
_raw_spin_lock = 0x1f0000;
printk = 0x1f0000;
usb_gadget_set_state = 0x1f0000;
outer_cache = 0x240000;
disable_irq = 0x1f0000;
enable_irq = 0x1f0000;
