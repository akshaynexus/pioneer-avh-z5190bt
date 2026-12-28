core::arch::global_asm!(
    r#"
    .text
    .global _start
    .type _start,%function
    .arm
_start:
    mov r11, #0
    mov lr, #0
    mov r4, r0
    ldr r1, [sp], #4
    mov r2, sp
    bic sp, sp, #7
    mov r5, sp
    sub sp, sp, #16
    mov r3, #0
    str r3, [sp]
    str r4, [sp, #4]
    str r5, [sp, #8]
    ldr r0, =entry
    bl __libc_start_main
    udf #0
"#
);
