//! CPU: Ricoh 2A03 (6502 without decimal mode).
//!
//! All 256 opcodes are decoded (151 documented plus the commonly used
//! undocumented opcodes). Each bus access advances the CPU and the rest of the
//! machine by one CPU cycle through `Bus::tick_cpu_cycle`.

mod opcodes;
#[cfg(test)]
mod tests;

use crate::address::CpuAddr;
use crate::bus::Bus;
use opcodes::{AddrMode, Mnemonic, OPCODES, Op};
use serde::{Deserialize, Serialize};

const FLAG_CARRY: u8 = 0x01;
const FLAG_ZERO: u8 = 0x02;
const FLAG_INTERRUPT_DISABLE: u8 = 0x04;
const FLAG_DECIMAL: u8 = 0x08;
const FLAG_BREAK: u8 = 0x10;
const FLAG_UNUSED: u8 = 0x20;
const FLAG_OVERFLOW: u8 = 0x40;
const FLAG_NEGATIVE: u8 = 0x80;

/// Ricoh 2A03 CPU state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cpu {
    a: u8,
    x: u8,
    y: u8,
    sp: u8,
    pc: CpuAddr,
    p: u8,
    cycles: u64,
    nmi_pending: bool,
    irq_line: bool,
    irq_pending: bool,
    halted: bool,
}

impl Cpu {
    /// Create a powered-on CPU before reset has been applied.
    pub fn new() -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            sp: 0xFD,
            pc: CpuAddr::new(0),
            p: FLAG_UNUSED | FLAG_INTERRUPT_DISABLE,
            cycles: 0,
            nmi_pending: false,
            irq_line: false,
            irq_pending: false,
            halted: false,
        }
    }

    /// Apply a hardware reset: 7 cycles, then load the reset vector.
    pub fn reset(&mut self, bus: &mut Bus) {
        self.a = 0;
        self.x = 0;
        self.y = 0;
        self.sp = 0xFD;
        self.p = FLAG_UNUSED | FLAG_INTERRUPT_DISABLE;
        self.pc = CpuAddr::new(0);
        self.cycles = 0;
        self.nmi_pending = false;
        self.irq_line = false;
        self.irq_pending = false;
        self.halted = false;

        for _ in 0..7 {
            bus.tick_cpu_cycle();
            self.cycles = self.cycles.wrapping_add(1);
        }
        let lo = bus.cpu_read(CpuAddr::new(0xFFFC));
        let hi = bus.cpu_read(CpuAddr::new(0xFFFD));
        self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
    }

    /// Execute one instruction (or service a pending interrupt).
    #[inline]
    pub fn step(&mut self, bus: &mut Bus) {
        if self.halted {
            return;
        }
        if let Some(page) = bus.take_oam_dma() {
            self.run_oam_dma(bus, page);
        }
        if let Some(addr) = bus.take_dmc_dma() {
            self.run_dmc_dma(bus, addr);
        }
        if self.nmi_pending {
            self.nmi_pending = false;
            self.irq_pending = false;
            self.service_interrupt(bus, 0xFFFA);
            return;
        }
        if self.irq_pending {
            self.irq_pending = false;
            self.service_interrupt(bus, 0xFFFE);
            return;
        }

        let pre_instruction_i = self.flag(FLAG_INTERRUPT_DISABLE);
        let opcode = self.fetch_byte(bus);
        let op = OPCODES[usize::from(opcode)];
        let is_rti = op.mnemonic == Mnemonic::RTI;
        let is_brk = op.mnemonic == Mnemonic::BRK;
        self.execute(bus, op);

        if self.halted {
            self.irq_pending = false;
        } else if is_brk {
            // BRK is an interrupt entry; its I-flag update happens immediately
            // and no IRQ may preempt the first handler instruction.
            self.irq_pending = false;
        } else {
            // The CPU polls IRQ during the penultimate cycle. CLI/SEI/PLP
            // change I on the last cycle, so that change affects recognition
            // one instruction later. RTI is the exception: its restored I
            // participates in the poll.
            let polled_i = if is_rti {
                self.flag(FLAG_INTERRUPT_DISABLE)
            } else {
                pre_instruction_i
            };
            let line = self.irq_line || bus.irq_line();
            self.irq_pending = line && !polled_i;
        }
    }

    /// Latch an NMI request (edge-triggered). Serviced at the next boundary.
    pub fn request_nmi(&mut self) {
        self.nmi_pending = true;
    }

    /// Set the level-sensitive IRQ line.
    pub fn set_irq_line(&mut self, active: bool) {
        self.irq_line = active;
    }

    /// Program counter.
    pub fn pc(&self) -> CpuAddr {
        self.pc
    }

    /// Accumulator.
    pub fn a(&self) -> u8 {
        self.a
    }

    /// X index register.
    pub fn x(&self) -> u8 {
        self.x
    }

    /// Y index register.
    pub fn y(&self) -> u8 {
        self.y
    }

    /// Stack pointer (low byte of `$0100+SP`).
    pub fn sp(&self) -> u8 {
        self.sp
    }

    /// Status register as logged by nestest (bit 5 set, bit 4 clear).
    pub fn p(&self) -> u8 {
        self.p
    }

    /// CPU cycles elapsed since the last reset.
    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Whether the CPU is halted by a KIL/JAM opcode.
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// Force the program counter (used by debuggers and the nestest harness).
    pub fn set_pc(&mut self, pc: CpuAddr) {
        self.pc = pc;
    }

    fn execute(&mut self, bus: &mut Bus, op: Op) {
        use Mnemonic::*;

        match op.mnemonic {
            LDA => {
                let value = self.read_operand(bus, op.mode);
                self.a = value;
                self.set_nz(value);
            }
            LDX => {
                let value = self.read_operand(bus, op.mode);
                self.x = value;
                self.set_nz(value);
            }
            LDY => {
                let value = self.read_operand(bus, op.mode);
                self.y = value;
                self.set_nz(value);
            }
            STA => {
                let addr = self.effective_address(bus, op.mode, true);
                let value = self.a;
                self.write_cycle(bus, addr, value);
            }
            STX => {
                let addr = self.effective_address(bus, op.mode, true);
                let value = self.x;
                self.write_cycle(bus, addr, value);
            }
            STY => {
                let addr = self.effective_address(bus, op.mode, true);
                let value = self.y;
                self.write_cycle(bus, addr, value);
            }
            TAX => {
                self.idle_cycle(bus);
                let value = self.a;
                self.x = value;
                self.set_nz(value);
            }
            TXA => {
                self.idle_cycle(bus);
                let value = self.x;
                self.a = value;
                self.set_nz(value);
            }
            TAY => {
                self.idle_cycle(bus);
                let value = self.a;
                self.y = value;
                self.set_nz(value);
            }
            TYA => {
                self.idle_cycle(bus);
                let value = self.y;
                self.a = value;
                self.set_nz(value);
            }
            TSX => {
                self.idle_cycle(bus);
                let value = self.sp;
                self.x = value;
                self.set_nz(value);
            }
            TXS => {
                self.idle_cycle(bus);
                self.sp = self.x;
            }
            PHA => {
                self.idle_cycle(bus);
                let value = self.a;
                self.push_byte(bus, value);
            }
            PHP => {
                self.idle_cycle(bus);
                let value = self.p | FLAG_BREAK;
                self.push_byte(bus, value);
            }
            PLA => {
                self.idle_cycle(bus);
                self.idle_cycle(bus);
                let value = self.pop_byte(bus);
                self.a = value;
                self.set_nz(value);
            }
            PLP => {
                self.idle_cycle(bus);
                self.idle_cycle(bus);
                let value = self.pop_byte(bus);
                self.set_status_from_stack(value);
            }
            ORA => {
                let value = self.read_operand(bus, op.mode);
                let result = self.a | value;
                self.a = result;
                self.set_nz(result);
            }
            AND => {
                let value = self.read_operand(bus, op.mode);
                let result = self.a & value;
                self.a = result;
                self.set_nz(result);
            }
            EOR => {
                let value = self.read_operand(bus, op.mode);
                let result = self.a ^ value;
                self.a = result;
                self.set_nz(result);
            }
            ADC => {
                let value = self.read_operand(bus, op.mode);
                self.adc(value);
            }
            SBC => {
                let value = self.read_operand(bus, op.mode);
                self.sbc(value);
            }
            CMP => {
                let value = self.read_operand(bus, op.mode);
                let register = self.a;
                self.compare(register, value);
            }
            CPX => {
                let value = self.read_operand(bus, op.mode);
                let register = self.x;
                self.compare(register, value);
            }
            CPY => {
                let value = self.read_operand(bus, op.mode);
                let register = self.y;
                self.compare(register, value);
            }
            BIT => {
                let value = self.read_operand(bus, op.mode);
                self.set_flag(FLAG_ZERO, (self.a & value) == 0);
                self.set_flag(FLAG_OVERFLOW, value & 0x40 != 0);
                self.set_flag(FLAG_NEGATIVE, value & 0x80 != 0);
            }
            ASL => self.rmw_instruction(bus, op.mode, Self::asl_value),
            LSR => self.rmw_instruction(bus, op.mode, Self::lsr_value),
            ROL => self.rmw_instruction(bus, op.mode, Self::rol_value),
            ROR => self.rmw_instruction(bus, op.mode, Self::ror_value),
            INC => self.rmw_instruction(bus, op.mode, Self::inc_value),
            DEC => self.rmw_instruction(bus, op.mode, Self::dec_value),
            INX => {
                self.idle_cycle(bus);
                let value = self.x.wrapping_add(1);
                self.x = value;
                self.set_nz(value);
            }
            INY => {
                self.idle_cycle(bus);
                let value = self.y.wrapping_add(1);
                self.y = value;
                self.set_nz(value);
            }
            DEX => {
                self.idle_cycle(bus);
                let value = self.x.wrapping_sub(1);
                self.x = value;
                self.set_nz(value);
            }
            DEY => {
                self.idle_cycle(bus);
                let value = self.y.wrapping_sub(1);
                self.y = value;
                self.set_nz(value);
            }
            CLC => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_CARRY, false);
            }
            SEC => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_CARRY, true);
            }
            CLI => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_INTERRUPT_DISABLE, false);
            }
            SEI => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_INTERRUPT_DISABLE, true);
            }
            CLV => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_OVERFLOW, false);
            }
            CLD => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_DECIMAL, false);
            }
            SED => {
                self.idle_cycle(bus);
                self.set_flag(FLAG_DECIMAL, true);
            }
            JMP => match op.mode {
                AddrMode::Absolute => {
                    let addr = self.effective_address(bus, op.mode, false);
                    self.pc = addr;
                }
                AddrMode::Indirect => {
                    let ptr = self.read_pointer(bus);
                    let lo = self.read_cycle(bus, CpuAddr::new(ptr));
                    let hi_addr = (ptr & 0xFF00) | (ptr.wrapping_add(1) & 0x00FF);
                    let hi = self.read_cycle(bus, CpuAddr::new(hi_addr));
                    self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
                }
                _ => unreachable!("JMP has only absolute/indirect modes"),
            },
            JSR => {
                let lo = self.fetch_byte(bus);
                self.idle_cycle(bus);
                let return_addr = self.pc.get();
                self.push_byte(bus, (return_addr >> 8) as u8);
                self.push_byte(bus, return_addr as u8);
                let hi = self.fetch_byte(bus);
                self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
            }
            RTS => {
                self.idle_cycle(bus);
                self.idle_cycle(bus);
                let lo = self.pop_byte(bus);
                let hi = self.pop_byte(bus);
                self.idle_cycle(bus);
                let addr = u16::from(lo) | (u16::from(hi) << 8);
                self.pc = CpuAddr::new(addr.wrapping_add(1));
            }
            RTI => {
                self.idle_cycle(bus);
                self.idle_cycle(bus);
                let status = self.pop_byte(bus);
                self.set_status_from_stack(status);
                let lo = self.pop_byte(bus);
                let hi = self.pop_byte(bus);
                self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
            }
            BRK => {
                self.fetch_byte(bus); // padding byte
                let pc = self.pc.get();
                self.push_byte(bus, (pc >> 8) as u8);
                self.push_byte(bus, pc as u8);
                let status = self.p | FLAG_BREAK;
                self.push_byte(bus, status);
                self.set_flag(FLAG_INTERRUPT_DISABLE, true);
                let lo = self.read_cycle(bus, CpuAddr::new(0xFFFE));
                let hi = self.read_cycle(bus, CpuAddr::new(0xFFFF));
                self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
            }
            BPL => {
                let taken = !self.flag(FLAG_NEGATIVE);
                self.branch(bus, taken);
            }
            BMI => {
                let taken = self.flag(FLAG_NEGATIVE);
                self.branch(bus, taken);
            }
            BVC => {
                let taken = !self.flag(FLAG_OVERFLOW);
                self.branch(bus, taken);
            }
            BVS => {
                let taken = self.flag(FLAG_OVERFLOW);
                self.branch(bus, taken);
            }
            BCC => {
                let taken = !self.flag(FLAG_CARRY);
                self.branch(bus, taken);
            }
            BCS => {
                let taken = self.flag(FLAG_CARRY);
                self.branch(bus, taken);
            }
            BNE => {
                let taken = !self.flag(FLAG_ZERO);
                self.branch(bus, taken);
            }
            BEQ => {
                let taken = self.flag(FLAG_ZERO);
                self.branch(bus, taken);
            }
            NOP => match op.mode {
                AddrMode::Implied | AddrMode::Accumulator => self.idle_cycle(bus),
                AddrMode::Immediate => {
                    self.fetch_byte(bus);
                }
                _ => {
                    let addr = self.effective_address(bus, op.mode, false);
                    self.read_cycle(bus, addr);
                }
            },
            SLO => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::slo_value);
            }
            RLA => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::rla_value);
            }
            SRE => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::sre_value);
            }
            RRA => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::rra_value);
            }
            SAX => {
                let addr = self.effective_address(bus, op.mode, true);
                let value = self.a & self.x;
                self.write_cycle(bus, addr, value);
            }
            LAX => {
                let value = self.read_operand(bus, op.mode);
                self.a = value;
                self.x = value;
                self.set_nz(value);
            }
            DCP => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::dcp_value);
            }
            ISB => {
                let addr = self.effective_address(bus, op.mode, true);
                self.rmw(bus, addr, Self::isb_value);
            }
            ANC => {
                let value = self.fetch_byte(bus);
                let result = self.a & value;
                self.a = result;
                self.set_flag(FLAG_CARRY, result & 0x80 != 0);
                self.set_nz(result);
            }
            ALR => {
                let value = self.fetch_byte(bus);
                let temp = self.a & value;
                self.set_flag(FLAG_CARRY, temp & 0x01 != 0);
                let result = temp >> 1;
                self.a = result;
                self.set_nz(result);
            }
            ARR => {
                let value = self.fetch_byte(bus);
                let temp = self.a & value;
                let carry_in = if self.flag(FLAG_CARRY) { 0x80 } else { 0 };
                let result = (temp >> 1) | carry_in;
                self.a = result;
                self.set_nz(result);
                self.set_flag(FLAG_CARRY, result & 0x40 != 0);
                self.set_flag(FLAG_OVERFLOW, ((result >> 6) ^ (result >> 5)) & 1 != 0);
            }
            AXS => {
                let value = self.fetch_byte(bus);
                let temp = self.a & self.x;
                let result = temp.wrapping_sub(value);
                self.set_flag(FLAG_CARRY, temp >= value);
                self.x = result;
                self.set_nz(result);
            }
            XAA => {
                let value = self.fetch_byte(bus);
                let result = (self.a | 0xEE) & self.x & value;
                self.a = result;
                self.set_nz(result);
            }
            LXA => {
                let value = self.fetch_byte(bus);
                let result = (self.a | 0xEE) & value;
                self.a = result;
                self.x = result;
                self.set_nz(result);
            }
            LAS => {
                let value = self.read_operand(bus, op.mode);
                let result = value & self.sp;
                self.a = result;
                self.x = result;
                self.sp = result;
                self.set_nz(result);
            }
            SHY => {
                let addr = self.effective_address(bus, op.mode, true);
                let high = (addr.get() >> 8) as u8;
                let value = self.y & high.wrapping_add(1);
                self.write_cycle(bus, addr, value);
            }
            SHX => {
                let addr = self.effective_address(bus, op.mode, true);
                let high = (addr.get() >> 8) as u8;
                let value = self.x & high.wrapping_add(1);
                self.write_cycle(bus, addr, value);
            }
            SHA => {
                let addr = self.effective_address(bus, op.mode, true);
                let high = (addr.get() >> 8) as u8;
                let value = self.a & self.x & high.wrapping_add(1);
                self.write_cycle(bus, addr, value);
            }
            TAS => {
                let addr = self.effective_address(bus, op.mode, true);
                let high = (addr.get() >> 8) as u8;
                self.sp = self.a & self.x;
                let value = self.sp & high.wrapping_add(1);
                self.write_cycle(bus, addr, value);
            }
            KIL => {
                self.halted = true;
            }
        }
    }

    fn read_operand(&mut self, bus: &mut Bus, mode: AddrMode) -> u8 {
        match mode {
            AddrMode::Immediate => self.fetch_byte(bus),
            AddrMode::Accumulator | AddrMode::Implied | AddrMode::Relative => {
                unreachable!("mode {mode:?} has no memory operand")
            }
            _ => {
                let addr = self.effective_address(bus, mode, false);
                self.read_cycle(bus, addr)
            }
        }
    }

    fn effective_address(&mut self, bus: &mut Bus, mode: AddrMode, force_dummy: bool) -> CpuAddr {
        match mode {
            AddrMode::ZeroPage => {
                let zp = self.fetch_byte(bus);
                CpuAddr::new(u16::from(zp))
            }
            AddrMode::ZeroPageX => {
                let zp = self.fetch_byte(bus);
                self.read_cycle(bus, CpuAddr::new(u16::from(zp)));
                CpuAddr::new(u16::from(zp.wrapping_add(self.x)))
            }
            AddrMode::ZeroPageY => {
                let zp = self.fetch_byte(bus);
                self.read_cycle(bus, CpuAddr::new(u16::from(zp)));
                CpuAddr::new(u16::from(zp.wrapping_add(self.y)))
            }
            AddrMode::Absolute => {
                let lo = self.fetch_byte(bus);
                let hi = self.fetch_byte(bus);
                CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8))
            }
            AddrMode::AbsoluteX => {
                let index = self.x;
                self.absolute_indexed(bus, index, force_dummy)
            }
            AddrMode::AbsoluteY => {
                let index = self.y;
                self.absolute_indexed(bus, index, force_dummy)
            }
            AddrMode::IndirectX => {
                let zp = self.fetch_byte(bus);
                self.read_cycle(bus, CpuAddr::new(u16::from(zp)));
                let pointer = zp.wrapping_add(self.x);
                let lo = self.read_cycle(bus, CpuAddr::new(u16::from(pointer)));
                let hi = self.read_cycle(bus, CpuAddr::new(u16::from(pointer.wrapping_add(1))));
                CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8))
            }
            AddrMode::IndirectY => {
                let zp = self.fetch_byte(bus);
                let lo = self.read_cycle(bus, CpuAddr::new(u16::from(zp)));
                let hi = self.read_cycle(bus, CpuAddr::new(u16::from(zp.wrapping_add(1))));
                let base = u16::from(lo) | (u16::from(hi) << 8);
                let index = self.y;
                self.indexed_base(bus, base, lo, index, force_dummy)
            }
            _ => unreachable!("mode {mode:?} has no effective address"),
        }
    }

    fn absolute_indexed(&mut self, bus: &mut Bus, index: u8, force_dummy: bool) -> CpuAddr {
        let lo = self.fetch_byte(bus);
        let hi = self.fetch_byte(bus);
        let base = u16::from(lo) | (u16::from(hi) << 8);
        self.indexed_base(bus, base, lo, index, force_dummy)
    }

    fn indexed_base(
        &mut self,
        bus: &mut Bus,
        base: u16,
        low: u8,
        index: u8,
        force_dummy: bool,
    ) -> CpuAddr {
        let effective = base.wrapping_add(u16::from(index));
        let crossed = (base & 0xFF00) != (effective & 0xFF00);
        if force_dummy || crossed {
            let wrong_low = low.wrapping_add(index);
            let wrong = (base & 0xFF00) | u16::from(wrong_low);
            self.read_cycle(bus, CpuAddr::new(wrong));
        }
        CpuAddr::new(effective)
    }

    fn read_pointer(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.fetch_byte(bus);
        let hi = self.fetch_byte(bus);
        u16::from(lo) | (u16::from(hi) << 8)
    }

    fn rmw_instruction(&mut self, bus: &mut Bus, mode: AddrMode, modify: fn(&mut Self, u8) -> u8) {
        if mode == AddrMode::Accumulator {
            self.idle_cycle(bus);
            let value = self.a;
            self.a = modify(self, value);
        } else {
            let addr = self.effective_address(bus, mode, true);
            self.rmw(bus, addr, modify);
        }
    }

    fn rmw(&mut self, bus: &mut Bus, addr: CpuAddr, modify: fn(&mut Self, u8) -> u8) {
        let old = self.read_cycle(bus, addr);
        self.write_cycle(bus, addr, old);
        let new = modify(self, old);
        self.write_cycle(bus, addr, new);
    }

    fn branch(&mut self, bus: &mut Bus, taken: bool) {
        let offset = self.fetch_byte(bus) as i8;
        if !taken {
            return;
        }
        self.idle_cycle(bus);
        let target = self.pc.wrapping_add(offset as i16 as u16);
        if target.page() != self.pc.page() {
            self.idle_cycle(bus);
        }
        self.pc = target;
    }

    fn adc(&mut self, value: u8) {
        let carry = u16::from(self.flag(FLAG_CARRY));
        let a = self.a;
        let sum = u16::from(a) + u16::from(value) + carry;
        let result = (sum & 0xFF) as u8;
        self.set_flag(FLAG_CARRY, sum > 0xFF);
        self.set_flag(FLAG_OVERFLOW, ((a ^ result) & (value ^ result) & 0x80) != 0);
        self.a = result;
        self.set_nz(result);
    }

    // The 2A03 ignores the decimal flag: SBC is always binary.
    fn sbc(&mut self, value: u8) {
        let carry = u16::from(self.flag(FLAG_CARRY));
        let a = self.a;
        let sum = u16::from(a) + u16::from(!value) + carry;
        let result = (sum & 0xFF) as u8;
        self.set_flag(FLAG_CARRY, sum > 0xFF);
        self.set_flag(
            FLAG_OVERFLOW,
            ((a ^ result) & (!value ^ result) & 0x80) != 0,
        );
        self.a = result;
        self.set_nz(result);
    }

    fn compare(&mut self, register: u8, value: u8) {
        let result = register.wrapping_sub(value);
        self.set_flag(FLAG_CARRY, register >= value);
        self.set_nz(result);
    }

    fn asl_value(&mut self, value: u8) -> u8 {
        self.set_flag(FLAG_CARRY, value & 0x80 != 0);
        let result = value << 1;
        self.set_nz(result);
        result
    }

    fn lsr_value(&mut self, value: u8) -> u8 {
        self.set_flag(FLAG_CARRY, value & 0x01 != 0);
        let result = value >> 1;
        self.set_nz(result);
        result
    }

    fn rol_value(&mut self, value: u8) -> u8 {
        let carry_in = u8::from(self.flag(FLAG_CARRY));
        self.set_flag(FLAG_CARRY, value & 0x80 != 0);
        let result = (value << 1) | carry_in;
        self.set_nz(result);
        result
    }

    fn ror_value(&mut self, value: u8) -> u8 {
        let carry_in = if self.flag(FLAG_CARRY) { 0x80 } else { 0 };
        self.set_flag(FLAG_CARRY, value & 0x01 != 0);
        let result = (value >> 1) | carry_in;
        self.set_nz(result);
        result
    }

    fn inc_value(&mut self, value: u8) -> u8 {
        let result = value.wrapping_add(1);
        self.set_nz(result);
        result
    }

    fn dec_value(&mut self, value: u8) -> u8 {
        let result = value.wrapping_sub(1);
        self.set_nz(result);
        result
    }

    fn slo_value(&mut self, value: u8) -> u8 {
        let result = self.asl_value(value);
        let a = self.a | result;
        self.a = a;
        self.set_nz(a);
        result
    }

    fn rla_value(&mut self, value: u8) -> u8 {
        let result = self.rol_value(value);
        let a = self.a & result;
        self.a = a;
        self.set_nz(a);
        result
    }

    fn sre_value(&mut self, value: u8) -> u8 {
        let result = self.lsr_value(value);
        let a = self.a ^ result;
        self.a = a;
        self.set_nz(a);
        result
    }

    fn rra_value(&mut self, value: u8) -> u8 {
        let result = self.ror_value(value);
        self.adc(result);
        result
    }

    fn dcp_value(&mut self, value: u8) -> u8 {
        let result = value.wrapping_sub(1);
        let a = self.a;
        self.compare(a, result);
        result
    }

    fn isb_value(&mut self, value: u8) -> u8 {
        let result = value.wrapping_add(1);
        self.sbc(result);
        result
    }

    fn set_nz(&mut self, value: u8) {
        self.set_flag(FLAG_ZERO, value == 0);
        self.set_flag(FLAG_NEGATIVE, value & 0x80 != 0);
    }

    fn set_flag(&mut self, flag: u8, value: bool) {
        if value {
            self.p |= flag;
        } else {
            self.p &= !flag;
        }
    }

    fn flag(&self, flag: u8) -> bool {
        self.p & flag != 0
    }

    fn set_status_from_stack(&mut self, value: u8) {
        let mask = FLAG_CARRY
            | FLAG_ZERO
            | FLAG_INTERRUPT_DISABLE
            | FLAG_DECIMAL
            | FLAG_OVERFLOW
            | FLAG_NEGATIVE;
        self.p = (value & mask) | FLAG_UNUSED;
    }

    fn push_byte(&mut self, bus: &mut Bus, value: u8) {
        let addr = CpuAddr::new(0x0100 | u16::from(self.sp));
        self.write_cycle(bus, addr, value);
        self.sp = self.sp.wrapping_sub(1);
    }

    fn pop_byte(&mut self, bus: &mut Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        let addr = CpuAddr::new(0x0100 | u16::from(self.sp));
        self.read_cycle(bus, addr)
    }

    fn service_interrupt(&mut self, bus: &mut Bus, vector: u16) {
        self.idle_cycle(bus);
        self.idle_cycle(bus);
        let pc = self.pc.get();
        self.push_byte(bus, (pc >> 8) as u8);
        self.push_byte(bus, pc as u8);
        let status = self.p & !FLAG_BREAK;
        self.push_byte(bus, status);
        self.set_flag(FLAG_INTERRUPT_DISABLE, true);
        let lo = self.read_cycle(bus, CpuAddr::new(vector));
        let hi = self.read_cycle(bus, CpuAddr::new(vector + 1));
        self.pc = CpuAddr::new(u16::from(lo) | (u16::from(hi) << 8));
    }

    fn run_oam_dma(&mut self, bus: &mut Bus, page: u8) {
        // 256 bytes, one read + one write cycle each, plus 1 or 2 alignment
        // cycles depending on CPU cycle parity.
        let total_cycles = if self.cycles % 2 == 0 { 513 } else { 514 };
        for _ in 512..total_cycles {
            self.idle_cycle(bus);
        }
        for byte in 0u16..256 {
            let addr = CpuAddr::new((u16::from(page) << 8) | byte);
            let value = self.read_cycle(bus, addr);
            bus.oam_dma_write(value);
            self.idle_cycle(bus);
        }
    }

    fn run_dmc_dma(&mut self, bus: &mut Bus, addr: u16) {
        // Approximate a DMC DMA steal: four CPU cycles with one memory read.
        self.idle_cycle(bus);
        self.idle_cycle(bus);
        let value = self.read_cycle(bus, CpuAddr::new(addr));
        self.idle_cycle(bus);
        bus.dmc_dma_write(value);
    }

    #[inline]
    fn read_cycle(&mut self, bus: &mut Bus, addr: CpuAddr) -> u8 {
        if bus.take_nmi() {
            self.nmi_pending = true;
        }
        let value = bus.cpu_read(addr);
        bus.tick_cpu_cycle();
        self.cycles = self.cycles.wrapping_add(1);
        value
    }

    #[inline]
    fn write_cycle(&mut self, bus: &mut Bus, addr: CpuAddr, value: u8) {
        if bus.take_nmi() {
            self.nmi_pending = true;
        }
        bus.cpu_write(addr, value);
        bus.tick_cpu_cycle();
        self.cycles = self.cycles.wrapping_add(1);
    }

    #[inline]
    fn idle_cycle(&mut self, bus: &mut Bus) {
        if bus.take_nmi() {
            self.nmi_pending = true;
        }
        bus.tick_cpu_cycle();
        self.cycles = self.cycles.wrapping_add(1);
    }

    #[inline]
    fn fetch_byte(&mut self, bus: &mut Bus) -> u8 {
        let addr = self.pc;
        let value = self.read_cycle(bus, addr);
        self.pc = self.pc.wrapping_add(1);
        value
    }
}

impl From<crate::state::legacy_v3::Cpu> for Cpu {
    fn from(value: crate::state::legacy_v3::Cpu) -> Self {
        Self {
            a: value.a,
            x: value.x,
            y: value.y,
            sp: value.sp,
            pc: CpuAddr::new(value.pc.0),
            p: value.p,
            cycles: value.cycles,
            nmi_pending: value.nmi_pending,
            irq_line: value.irq_line,
            irq_pending: value.irq_pending,
            halted: value.halted,
        }
    }
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}
