@ Hand-written pixel loops for the 8.11 controller, included by
@ panel/src/draw/kernel.rs. Everything else in the image is compiled soft
@ float. tools/neon-check.sh rejects VFP and NEON outside the avh_neon_* symbols.
@
@ Registers: only d0-d7 and d16-d31. AAPCS lets a callee change those and the
@ stock kernel saves all 32 with each task. d8-d15 belong to the caller. Do
@ not use saturating instructions: they set the sticky QC flag in FPSCR.
@ Nothing here may assume more than 4-byte alignment.
    .syntax unified
    .arch armv7-a
    .fpu neon
    .arm

    .macro leaf name
    .section .text.\name, "ax", %progbits
    .global \name
    .type \name, %function
    .balign 32
\name:
    .endm
    .macro done name
    .ltorg
    .size \name, . - \name
    .endm

@ void avh_copy_up(uint32_t *to, const uint32_t *from, uint32_t words)
@ Ascending, for to < from or separate rows.
    leaf avh_copy_up
    subs r2, r2, #8
    blo 2f
    push {r4-r9}
1:  pld [r1, #96]
    ldmia r1!, {r3-r9, r12}
    subs r2, r2, #8
    stmia r0!, {r3-r9, r12}
    bhs 1b
    pop {r4-r9}
2:  adds r2, r2, #8
    bxeq lr
3:  ldr r3, [r1], #4
    subs r2, r2, #1
    str r3, [r0], #4
    bne 3b
    bx lr
    done avh_copy_up

@ void avh_copy_down(uint32_t *to, const uint32_t *from, uint32_t words)
@ Descending, for to > from in the same row.
    leaf avh_copy_down
    add r0, r0, r2, lsl #2
    add r1, r1, r2, lsl #2
    subs r2, r2, #8
    blo 2f
    push {r4-r9}
1:  pld [r1, #-128]
    ldmdb r1!, {r3-r9, r12}
    subs r2, r2, #8
    stmdb r0!, {r3-r9, r12}
    bhs 1b
    pop {r4-r9}
2:  adds r2, r2, #8
    bxeq lr
3:  ldr r3, [r1, #-4]!
    subs r2, r2, #1
    str r3, [r0, #-4]!
    bne 3b
    bx lr
    done avh_copy_down

@ uint32_t avh_neon_probe(void)
@ 1 if this task may use NEON. Privileged. Ordered so that no step can fault:
@ CP15 first, then the VFP system registers.
    leaf avh_neon_probe
    ldr r1, =0xa0d91128         @ stock kernel saves VFP/NEON per task and IRQ
    ldr r1, [r1]
    mov r0, #0
    cmp r1, #1
    bxne lr
    mrc p15, 0, r1, c1, c0, 2   @ CPACR: cp10 and cp11 full, D32DIS and ASEDIS clear
    ldr r2, =0xc0f00000
    and r1, r1, r2
    cmp r1, #0x00f00000
    bxne lr
    vmrs r1, fpexc
    tst r1, #0x40000000         @ EN
    bxeq lr
    vmrs r1, mvfr0
    and r1, r1, #0xf
    cmp r1, #2                  @ 32 double registers
    bxne lr
    vmrs r1, mvfr1
    tst r1, #0xf00              @ NEON load/store
    tstne r1, #0xf000           @ NEON integer
    movne r0, #1
    bx lr
    done avh_neon_probe

@ void avh_neon_span(uint32_t *to, uint32_t n, const int32_t c[6])
@ n is a positive multiple of 8. c is the rounded 16.16 R, G, B at the first
@ pixel, then the change per pixel. Alpha is 255.
    leaf avh_neon_span
    adr r3, 2f
    vld1.32 {d30, d31}, [r3]
    vld1.32 {d4, d5, d6}, [r2]
    vdup.32 q8, d4[0]
    vdup.32 q9, d4[1]
    vdup.32 q10, d5[0]
    vmla.i32 q8, q15, d5[1]
    vmla.i32 q9, q15, d6[0]
    vmla.i32 q10, q15, d6[1]
    vdup.32 q11, d5[1]
    vdup.32 q12, d6[0]
    vdup.32 q13, d6[1]
    vshl.i32 q11, q11, #2
    vshl.i32 q12, q12, #2
    vshl.i32 q13, q13, #2
    vmov.i8 d3, #255
1:  vadd.i32 q14, q8, q11
    vadd.i32 q15, q9, q12
    vshrn.i32 d4, q8, #16
    vshrn.i32 d6, q9, #16
    vshrn.i32 d5, q14, #16
    vshrn.i32 d7, q15, #16
    vadd.i32 q8, q14, q11
    vadd.i32 q9, q15, q12
    vmovn.i16 d0, q2
    vmovn.i16 d1, q3
    vadd.i32 q14, q10, q13
    vshrn.i32 d4, q10, #16
    vshrn.i32 d5, q14, #16
    vadd.i32 q10, q14, q13
    vmovn.i16 d2, q2
    subs r1, r1, #8
    vst4.8 {d0-d3}, [r0]!
    bgt 1b
    bx lr
    .balign 4
2:  .word 0, 1, 2, 3
    done avh_neon_span

@ void avh_neon_lerp(uint32_t *to, const uint16_t (*a)[4], const uint16_t (*b)[4],
@                    uint32_t n, uint32_t f)
@ n is a positive multiple of 8. Each row holds 8.8 R, B, G and padding.
@ Writes (a * (256 - f) + b * f + 32768) >> 16 with alpha 255.
    leaf avh_neon_lerp
    ldr r12, [sp]
    vdup.16 d30, r12
    rsb r12, r12, #256
    vdup.16 d31, r12
    vmov.i8 d3, #255
1:  pld [r1, #128]
    vld4.16 {d16-d19}, [r1]!
    pld [r2, #128]
    vld4.16 {d20-d23}, [r2]!
    vmull.u16 q12, d16, d31
    vmull.u16 q13, d18, d31
    vmull.u16 q14, d17, d31
    vmlal.u16 q12, d20, d30
    vmlal.u16 q13, d22, d30
    vmlal.u16 q14, d21, d30
    vrshrn.i32 d0, q12, #16
    vrshrn.i32 d1, q13, #16
    vrshrn.i32 d2, q14, #16
    vld4.16 {d16-d19}, [r1]!
    vld4.16 {d20-d23}, [r2]!
    vmull.u16 q12, d16, d31
    vmull.u16 q13, d18, d31
    vmull.u16 q14, d17, d31
    vmlal.u16 q12, d20, d30
    vmlal.u16 q13, d22, d30
    vmlal.u16 q14, d21, d30
    vmov d4, d0
    vmov d6, d1
    vrshrn.i32 d5, q12, #16
    vrshrn.i32 d7, q13, #16
    vrshrn.i32 d23, q14, #16
    vmov d22, d2
    vmovn.i16 d0, q2
    vmovn.i16 d1, q3
    vmovn.i16 d2, q11
    subs r3, r3, #8
    vst4.8 {d0-d3}, [r0]!
    bgt 1b
    bx lr
    done avh_neon_lerp

@ void avh_neon_blend(uint32_t *to, uint32_t n, uint32_t rgb, uint32_t a)
@ n is a positive multiple of 8, rgb is 0xBBGGRR. Each channel becomes
@ x = to * (255 - a) + rgb * a + 127, then (x + 1 + (x >> 8)) >> 8. Alpha stays.
    leaf avh_neon_blend
    vmov.i16 q3, #127
    vdup.8 d4, r3
    rsb r3, r3, #255
    vmov q10, q3
    vmov q11, q3
    vdup.8 d16, r2
    lsr r2, r2, #8
    vdup.8 d17, r2
    lsr r2, r2, #8
    vdup.8 d18, r2
    vmlal.u8 q10, d16, d4
    vmlal.u8 q11, d17, d4
    vmlal.u8 q3, d18, d4
    vmov.i16 q12, #1
    vdup.8 d4, r3
1:  pld [r0, #128]
    vld4.8 {d0-d3}, [r0]
    vmull.u8 q8, d0, d4
    vmull.u8 q9, d1, d4
    vmull.u8 q13, d2, d4
    vadd.i16 q8, q8, q10
    vadd.i16 q9, q9, q11
    vadd.i16 q13, q13, q3
    vsra.u16 q8, q8, #8
    vsra.u16 q9, q9, #8
    vsra.u16 q13, q13, #8
    vaddhn.i16 d0, q8, q12
    vaddhn.i16 d1, q9, q12
    vaddhn.i16 d2, q13, q12
    subs r1, r1, #8
    vst4.8 {d0-d3}, [r0]!
    bgt 1b
    bx lr
    done avh_neon_blend

    .text
