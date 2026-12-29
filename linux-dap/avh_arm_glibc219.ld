/*
 * avh_arm_glibc219.ld - Ensure .rel.dyn and .rel.plt stay strictly adjacent
 * for Pioneer's stock glibc 2.19 dynamic linker (ld-2.19-2014.04.so).
 *
 * By default, ld.lld on ARM places .ARM.exidx between .rel.dyn and .rel.plt.
 * glibc 2.19's elf/dynamic-link.h assumes DT_REL and DT_JMPREL are contiguous
 * when binding eagerly (BIND_NOW / LD_BIND_NOW=1), causing it to parse
 * .ARM.exidx bytes as Elf32_Rel entries and SIGSEGV before main().
 * Moving .ARM.exidx after .rodata keeps .rel.dyn + .rel.plt strictly contiguous
 * (matching Pioneer's stock GNU ld binaries).
 */
SECTIONS {
    .ARM.exidx : { *(.ARM.exidx*) }
} INSERT AFTER .text;
