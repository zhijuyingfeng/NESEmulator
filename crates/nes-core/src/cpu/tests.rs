use super::*;
use crate::cartridge::{Cartridge, HEADER_LEN};

fn test_bus_with_vectors(code: &[u8], nmi_vector: u16, irq_vector: u16) -> Bus {
    let mut prg = vec![0u8; 16 * 1024];
    prg[..code.len()].copy_from_slice(code);
    prg[0x3FFA] = nmi_vector as u8;
    prg[0x3FFB] = (nmi_vector >> 8) as u8;
    prg[0x3FFC] = 0x00;
    prg[0x3FFD] = 0x80; // reset vector -> $8000
    prg[0x3FFE] = irq_vector as u8;
    prg[0x3FFF] = (irq_vector >> 8) as u8;

    let mut rom = vec![0u8; HEADER_LEN];
    rom[..4].copy_from_slice(b"NES\x1A");
    rom[4] = 1; // 16 KiB PRG, CHR RAM
    rom.extend_from_slice(&prg);
    Bus::new(Cartridge::parse(&rom).expect("valid test ROM")).expect("NROM mapper")
}

fn test_bus(code: &[u8]) -> Bus {
    test_bus_with_vectors(code, 0x8200, 0x8300)
}

fn prepared(code: &[u8]) -> (Cpu, Bus) {
    let mut bus = test_bus(code);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    (cpu, bus)
}

#[test]
fn reset_and_first_instruction_timing() {
    let mut bus = test_bus(&[0xA9, 0x42]); // LDA #$42
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);

    assert_eq!(cpu.pc(), CpuAddr::new(0x8000));
    assert_eq!(
        (cpu.a(), cpu.x(), cpu.y(), cpu.p(), cpu.sp()),
        (0, 0, 0, 0x24, 0xFD)
    );
    assert_eq!(cpu.cycles(), 7);
    assert_eq!(bus.ppu_position(), (0, 21));

    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0x42);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8002));
    assert_eq!(cpu.cycles(), 9);
    assert_eq!(bus.ppu_position(), (0, 27));
}

#[test]
fn adc_sets_overflow_and_binary_flags() {
    let mut bus = test_bus(&[0xA9, 0x50, 0x69, 0x50]); // LDA #$50; ADC #$50
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);

    assert_eq!(cpu.a(), 0xA0);
    assert_eq!(cpu.p(), 0xE4); // N and V set; C and Z clear
    assert_eq!(cpu.cycles(), 11);
}

#[test]
fn decimal_flag_is_ignored_by_adc() {
    let mut bus = test_bus(&[0xF8, 0xA9, 0x09, 0x69, 0x01]); // SED; LDA #$09; ADC #$01
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);

    assert_eq!(cpu.a(), 0x0A); // would be $10 with BCD
    assert_ne!(cpu.p() & FLAG_DECIMAL, 0);
    assert_eq!(cpu.p() & FLAG_CARRY, 0);
}

#[test]
fn sbc_with_borrow_sets_carry() {
    let mut bus = test_bus(&[0xA9, 0x10, 0x38, 0xE9, 0x01]); // LDA #$10; SEC; SBC #$01
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);

    assert_eq!(cpu.a(), 0x0F);
    assert_ne!(cpu.p() & FLAG_CARRY, 0);
    assert_eq!(cpu.p() & (FLAG_OVERFLOW | FLAG_NEGATIVE | FLAG_ZERO), 0);
    assert_eq!(cpu.cycles(), 13);
}

#[test]
fn brk_pushes_return_address_and_status() {
    let mut bus = test_bus_with_vectors(&[0x00, 0xEA], 0x8200, 0x8100);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);

    assert_eq!(cpu.pc(), CpuAddr::new(0x8100));
    assert_eq!(cpu.sp(), 0xFA);
    assert_eq!(cpu.cycles(), 14);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FB)), 0x34); // P | B
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FC)), 0x02); // PCL of $8002
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FD)), 0x80); // PCH of $8002
}

#[test]
fn nmi_and_irq_use_their_vectors() {
    let mut bus = test_bus(&[0xEA]);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);

    cpu.request_nmi();
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8200));
    assert_eq!(cpu.cycles(), 14);
    assert_eq!(cpu.sp(), 0xFA);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FB)), 0x24); // B clear

    let mut bus = test_bus(&[0x58, 0xEA, 0xEA]); // CLI; NOP; NOP
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus); // CLI clears I
    assert_eq!(cpu.pc(), CpuAddr::new(0x8001));
    assert_eq!(cpu.p() & FLAG_INTERRUPT_DISABLE, 0);

    cpu.set_irq_line(true);
    cpu.step(&mut bus); // IRQ is polled at the end of this NOP
    assert_eq!(cpu.pc(), CpuAddr::new(0x8002));
    assert_eq!(cpu.cycles(), 11);
    cpu.step(&mut bus); // IRQ is serviced at the next instruction boundary
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 18);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FB)), 0x20); // I clear in pushed P
}

#[test]
fn irq_after_cli_executes_one_more_instruction() {
    let (mut cpu, mut bus) = prepared(&[0x58, 0xEA, 0xEA]); // CLI; NOP; NOP
    cpu.step(&mut bus);
    cpu.set_irq_line(true);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8002));
    assert_eq!(cpu.cycles(), 11);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 18);
}

#[test]
fn sei_does_not_mask_irq_recognized_before_the_flag_change() {
    let (mut cpu, mut bus) = prepared(&[0x58, 0x78, 0xEA]); // CLI; SEI; NOP
    cpu.step(&mut bus); // CLI: I=0
    cpu.set_irq_line(true);
    cpu.step(&mut bus); // SEI: poll uses old I=0
    assert_eq!(cpu.pc(), CpuAddr::new(0x8002));
    assert_eq!(cpu.cycles(), 11);
    assert_ne!(cpu.p() & FLAG_INTERRUPT_DISABLE, 0);
    cpu.step(&mut bus); // IRQ still taken
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 18);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FB)), 0x24);
}

#[test]
fn plp_delays_irq_recognition() {
    let mut bus = test_bus(&[0x28, 0xEA, 0xEA]); // PLP; NOP; NOP
    bus.cpu_write(CpuAddr::new(0x01FE), 0x20); // I=0, U=1
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.set_irq_line(true);
    cpu.step(&mut bus); // PLP: poll uses old I=1
    assert_eq!(cpu.pc(), CpuAddr::new(0x8001));
    assert_eq!(cpu.cycles(), 11);
    assert_eq!(cpu.p() & FLAG_INTERRUPT_DISABLE, 0);
    cpu.step(&mut bus); // NOP: poll now sees I=0
    assert_eq!(cpu.pc(), CpuAddr::new(0x8002));
    assert_eq!(cpu.cycles(), 13);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 20);
}

#[test]
fn rti_restored_i_participates_in_irq_poll() {
    let mut bus = test_bus(&[0x40, 0xEA]); // RTI
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    bus.cpu_write(CpuAddr::new(0x01FB), 0x20); // P: U=1, I=0
    bus.cpu_write(CpuAddr::new(0x01FC), 0x34);
    bus.cpu_write(CpuAddr::new(0x01FD), 0x12); // return PC = $1234
    cpu.sp = 0xFA;
    cpu.set_irq_line(true);
    cpu.step(&mut bus); // RTI
    assert_eq!(cpu.pc(), CpuAddr::new(0x1234));
    assert_eq!(cpu.cycles(), 13);
    assert_eq!(cpu.p() & FLAG_INTERRUPT_DISABLE, 0);
    cpu.step(&mut bus); // IRQ serviced immediately on the next boundary
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 20);
}

#[test]
fn irq_is_masked_while_i_is_set() {
    let (mut cpu, mut bus) = prepared(&[0xEA, 0xEA, 0xEA]);
    cpu.set_irq_line(true);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.pc(), CpuAddr::new(0x8003));
    assert_eq!(cpu.cycles(), 13);
}

#[test]
fn nmi_takes_priority_over_pending_irq() {
    let (mut cpu, mut bus) = prepared(&[0x58, 0xEA, 0xEA]); // CLI; NOP; NOP
    cpu.step(&mut bus); // CLI
    cpu.set_irq_line(true);
    cpu.step(&mut bus); // NOP sets pending IRQ
    cpu.request_nmi();
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8200));
    assert_eq!(cpu.cycles(), 18);
    assert_eq!(cpu.sp(), 0xFA);
}

#[test]
fn arr_sets_carry_and_overflow_from_result() {
    let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, 0x18, 0x6B, 0x60]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0x30);
    assert_eq!(cpu.p(), 0x64); // C=0, V=1, N=0, Z=0
    assert_eq!(cpu.cycles(), 13);

    let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, 0x38, 0x6B, 0x60]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0xB0);
    assert_eq!(cpu.p(), 0xE4); // N=1, V=1, C=0, Z=0
}

#[test]
fn jmp_indirect_wraps_the_pointer_within_the_page() {
    let mut bus = test_bus(&[0x6C, 0xFF, 0x02]); // JMP ($02FF)
    bus.cpu_write(CpuAddr::new(0x02FF), 0x34);
    bus.cpu_write(CpuAddr::new(0x0200), 0x12);
    bus.cpu_write(CpuAddr::new(0x0300), 0x99); // must not be used
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x1234));
    assert_eq!(cpu.cycles(), 12);
}

#[test]
fn branch_page_cross_cost() {
    let (mut cpu, mut bus) = prepared(&[0xA9, 0x01, 0xD0, 0x80]); // LDA #1; BNE -128
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x7F84));
    assert_eq!(cpu.cycles(), 13); // 7 + 2 + 2 + 1 taken + 1 page cross
}

#[test]
fn indexed_load_dummy_reads_wrong_then_effective_address() {
    let mut bus = test_bus(&[0xA2, 0xFF, 0xBD, 0xF0, 0x02]); // LDX #$FF; LDA $02F0,X
    bus.cpu_write(CpuAddr::new(0x03EF), 0x77);
    bus.cpu_write(CpuAddr::new(0x02EF), 0x99);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    bus.read_log.clear();
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0x77);
    assert_eq!(cpu.cycles(), 14);
    let wrong = bus
        .read_log
        .iter()
        .position(|&addr| addr == CpuAddr::new(0x02EF))
        .expect("dummy read at the un-fixed high byte");
    let effective = bus
        .read_log
        .iter()
        .position(|&addr| addr == CpuAddr::new(0x03EF))
        .expect("read at the effective address");
    assert!(wrong < effective);
}

#[test]
fn indexed_store_dummy_reads_unfixed_high_byte() {
    let mut bus = test_bus(&[0xA9, 0xAA, 0xA2, 0xFF, 0x9D, 0xF0, 0x02]);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    bus.read_log.clear();
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.cycles(), 16);
    assert!(bus.read_log.contains(&CpuAddr::new(0x02EF)));
    assert!(!bus.read_log.contains(&CpuAddr::new(0x03EF)));
    assert_eq!(bus.cpu_read(CpuAddr::new(0x03EF)), 0xAA);
}

#[test]
fn rmw_writes_old_then_new_value() {
    let mut bus = test_bus(&[0xEE, 0x00, 0x03]); // INC $0300
    bus.cpu_write(CpuAddr::new(0x0300), 0x7F);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    bus.write_log.clear();
    cpu.step(&mut bus);
    assert_eq!(cpu.cycles(), 13);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0300)), 0x80);
    assert_eq!(
        bus.write_log,
        vec![(CpuAddr::new(0x0300), 0x7F), (CpuAddr::new(0x0300), 0x80)]
    );
    assert_ne!(cpu.p() & FLAG_NEGATIVE, 0);
}

#[test]
fn stack_pointer_wraps_without_affecting_ram_mirroring() {
    let (mut cpu, mut bus) = prepared(&[0xA2, 0x00, 0x9A, 0xA9, 0x42, 0x48]);
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.pc(), CpuAddr::new(0x8006));
    assert_eq!(cpu.cycles(), 16);
    assert_eq!(cpu.sp(), 0xFF);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0100)), 0x42);
}

#[test]
fn kil_opcodes_halt_cpu() {
    for opcode in [
        0x02, 0x12, 0x22, 0x32, 0x42, 0x52, 0x62, 0x72, 0x92, 0xB2, 0xD2, 0xF2,
    ] {
        let (mut cpu, mut bus) = prepared(&[opcode, 0xEA]);
        cpu.step(&mut bus);
        assert!(cpu.is_halted(), "opcode {opcode:#04x}");
        assert_eq!(cpu.pc(), CpuAddr::new(0x8001));
    }
}

#[test]
fn immediate_nop_variants_advance_without_side_effects() {
    for opcode in [0x82, 0x89, 0xC2, 0xE2] {
        let (mut cpu, mut bus) = prepared(&[opcode, 0xAA, 0xEA]);
        cpu.step(&mut bus);
        assert_eq!(cpu.pc(), CpuAddr::new(0x8002), "opcode {opcode:#04x}");
        assert_eq!(cpu.cycles(), 9, "opcode {opcode:#04x}");
        assert_eq!(cpu.a(), 0, "opcode {opcode:#04x}");
    }
}

#[test]
fn anc_variants_and_and_flag_correction() {
    for opcode in [0x0B, 0x2B] {
        let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, opcode, 0x80]);
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        assert_eq!(cpu.a(), 0x80, "opcode {opcode:#04x}");
        assert_ne!(cpu.p() & FLAG_CARRY, 0);
        assert_ne!(cpu.p() & FLAG_NEGATIVE, 0);
        assert_eq!(cpu.p() & FLAG_ZERO, 0);
        assert_eq!(cpu.cycles(), 11);
    }
}

#[test]
fn alr_axs_xaa_lxa_semantics() {
    let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, 0x4B, 0x03]); // ALR #$03
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0x01);
    assert_eq!(cpu.p(), 0x25); // C=1, N=0, Z=0
    assert_eq!(cpu.cycles(), 11);

    let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, 0xA2, 0x0F, 0xCB, 0x05]); // AXS #$05
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.x(), 0x0A);
    assert_eq!(cpu.p(), 0x25);
    assert_eq!(cpu.cycles(), 13);

    let (mut cpu, mut bus) = prepared(&[0xA9, 0xFF, 0xA2, 0x0F, 0x8B, 0x0F]); // XAA #$0F
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a(), 0x0F);
    assert_eq!(cpu.p(), 0x24);
    assert_eq!(cpu.cycles(), 13);

    let (mut cpu, mut bus) = prepared(&[0xA9, 0x00, 0xAB, 0xFF]); // LXA #$FF
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!((cpu.a(), cpu.x()), (0xEE, 0xEE));
    assert_eq!(cpu.p(), 0xA4);
    assert_eq!(cpu.cycles(), 11);
}

#[test]
fn las_loads_a_x_and_sp() {
    let mut bus = test_bus(&[0xA2, 0xFF, 0x9A, 0xBB, 0x00, 0x02]);
    bus.cpu_write(CpuAddr::new(0x0200), 0xF3);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    assert_eq!((cpu.a(), cpu.x(), cpu.sp()), (0xF3, 0xF3, 0xF3));
    assert_eq!(cpu.p(), 0xA4);
    assert_eq!(cpu.cycles(), 15);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8006));
}

#[test]
fn shy_shx_sha_tas_store_formulas() {
    let mut bus = test_bus(&[0xA0, 0xAB, 0x9C, 0x00, 0x02]); // LDY #$AB; SHY $0200,X
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.cycles(), 14);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0200)), 0x03);

    let mut bus = test_bus(&[0xA2, 0xCD, 0x9E, 0x00, 0x02]); // LDX #$CD; SHX $0200,Y
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.cycles(), 14);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0200)), 0x01);

    let mut bus = test_bus(&[0xA9, 0xFF, 0xA2, 0x0F, 0x9F, 0x00, 0x02]); // SHA $0200,Y
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.cycles(), 16);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0200)), 0x03);

    let mut bus = test_bus(&[0xA9, 0xFF, 0xA2, 0x0F, 0x93, 0x10]); // SHA ($10),Y
    bus.cpu_write(CpuAddr::new(0x0010), 0x00);
    bus.cpu_write(CpuAddr::new(0x0011), 0x02);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.cycles(), 17);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0200)), 0x03);

    let mut bus = test_bus(&[0xA9, 0xFF, 0xA2, 0x0F, 0x9B, 0x00, 0x02]); // TAS $0200,Y
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.cycles(), 16);
    assert_eq!(cpu.sp(), 0x0F);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x0200)), 0x03);
}
