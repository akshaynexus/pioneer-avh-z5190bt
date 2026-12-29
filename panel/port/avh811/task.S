/* AAPCS32, one synchronous call from the UI task, never from an IRQ or the
 * compositor. An application panic abandons the private instance for this
 * boot. No unwinding across Rust or through the stock task. */
.syntax unified
.arm
.section .text.avh_call,"ax",%progbits
.global avh_call
.type avh_call,%function
avh_call:
    push {r4-r11, r12, lr}
    ldr r2, =avh_saved_stack
    str sp, [r2]
    mov r3, r0
    mov r0, r1
    ldr sp, =__stack_top
    blx r3
    ldr r2, =avh_saved_stack
    ldr sp, [r2]
    mov r3, #0
    str r3, [r2]
    pop {r4-r11, r12, pc}
.size avh_call, .-avh_call

.global material_board_fault
.type material_board_fault,%function
material_board_fault:
    ldr r2, =avh_saved_stack
    ldr r3, [r2]
    cmp r3, #0
    beq .Loutside
    mov sp, r3
    mov r3, #0
    str r3, [r2]
    mvn r0, #126
    pop {r4-r11, r12, pc}
.Loutside:
    /* No return address outside a task call is valid. This is unreachable
     * in this link. The compositor never enters Rust. */
    udf #0
.size material_board_fault, .-material_board_fault
.ltorg
.section .bss.avh_saved_stack,"aw",%nobits
.balign 4
avh_saved_stack:
    .space 4
.section .note.GNU-stack,"",%progbits
