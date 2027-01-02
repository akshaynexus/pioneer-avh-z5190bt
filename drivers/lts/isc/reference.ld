ENTRY(isc_send)
SECTIONS {
 .text 0x100000 : { *(.text) }
 .bss 0x200000 : { *(.bss) }
 /DISCARD/ : { *(.ARM.exidx*) }
}
_raw_spin_lock_irqsave = 0x1f0000;
_raw_spin_unlock_irqrestore = 0x1f0000;
request_threaded_irq = 0x1f0004;
__wake_up = 0x1f0008;
prepare_to_wait_event = 0x1f000c;
schedule_timeout = 0x1f0010;
finish_wait = 0x1f0014;
__arm_ioremap = 0x1f0018;
remap_pfn_range = 0x1f001c;
