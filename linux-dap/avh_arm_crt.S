/*
 * avh_arm_crt.S - Minimal PIC ARMv7 EABI _start entry for glibc 2.19 dynamic executables.
 *
 * Calls __libc_start_main(main, argc, argv, NULL, NULL, rtld_fini, stack_end)
 * with 8-byte AAPCS stack alignment so ARMv7 executables link cleanly against
 * Pioneer's stock /lib/libc.so.6 + /lib/ld-linux-armhf.so.3 via ld.lld.
 */
.syntax unified
.eabi_attribute 28, 1           /* Tag_ABI_VFP_args = VFP registers (hard-float) */
.text
.global _start
.type _start, %function
_start:
    mov     fp, #0
    mov     lr, #0
    pop     {r1}                /* r1 = argc */
    mov     r2, sp              /* r2 = argv */
    mov     r3, #0              /* r3 = init (NULL) */
    mov     ip, sp              /* stack_end */
    push    {ip}                /* stack arg 7: stack_end */
    push    {r0}                /* stack arg 6: rtld_fini (from ld.so) */
    push    {r3}                /* stack arg 5: fini (NULL) */
    ldr     r0, .Lgot
.Lpic:
    add     r0, pc, r0
    ldr     ip, .Lmain_got
    ldr     r0, [r0, ip]        /* r0 = &main */
    bl      __libc_start_main(PLT)
    bl      _exit(PLT)
.align 2
.Lgot:
    .word   _GLOBAL_OFFSET_TABLE_ - (.Lpic + 8)
.Lmain_got:
    .word   main(GOT)
.size _start, . - _start
