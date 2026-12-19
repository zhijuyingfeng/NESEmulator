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

    let mut bus = test_bus(&[0x58, 0xEA]); // CLI; NOP
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    cpu.step(&mut bus); // CLI clears I
    assert_eq!(cpu.pc(), CpuAddr::new(0x8001));
    assert_eq!(cpu.p() & FLAG_INTERRUPT_DISABLE, 0);

    cpu.set_irq_line(true);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc(), CpuAddr::new(0x8300));
    assert_eq!(cpu.cycles(), 16);
    assert_eq!(bus.cpu_read(CpuAddr::new(0x01FB)), 0x20); // I clear in pushed P
}
