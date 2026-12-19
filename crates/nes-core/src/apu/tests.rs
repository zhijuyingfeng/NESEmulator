use super::*;

fn test_apu() -> Apu {
    Apu::new(1_789_773, 48_000)
}

#[test]
fn apu_starts_silent_without_irq() {
    let mut apu = test_apu();
    assert!(!apu.irq_line());
    assert_eq!(apu.read_status() & 0x7F, 0);
    let mut samples = Vec::new();
    for _ in 0..10_000 {
        apu.tick_cpu_cycle();
    }
    apu.drain_audio(&mut samples);
    assert!(!samples.is_empty());
    assert!(samples.iter().all(|&sample| sample == 0.0));
}

#[test]
fn writing_4015_enables_and_disables_length_counters() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4003, 0x18); // length index 3 -> 2
    assert_eq!(apu.pulse1.length, 2);

    apu.write_register(0x4015, 0x00);
    assert_eq!(apu.pulse1.length, 0);
    // Triggering while disabled must not load the length counter.
    apu.write_register(0x4003, 0x18);
    assert_eq!(apu.pulse1.length, 0);

    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4003, 0x18);
    assert_eq!(apu.pulse1.length, 2);
}

#[test]
fn writing_4017_80_clocks_length_immediately() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0x00);
    apu.write_register(0x4003, 0x18); // length = 2
    assert_eq!(apu.pulse1.length, 2);

    apu.write_register(0x4017, 0x80); // 5-step mode, immediate clock
    assert_eq!(apu.pulse1.length, 1);

    apu.write_register(0x4017, 0x00); // 4-step mode, no immediate clock
    assert_eq!(apu.pulse1.length, 1);
}

#[test]
fn length_counters_are_clocked_by_half_frame_events() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0x00);
    apu.write_register(0x4003, 0x18); // length = 2
    apu.write_register(0x4017, 0x00); // reset frame counter

    for _ in 0..14913 {
        apu.tick_cpu_cycle();
    }
    assert_eq!(apu.pulse1.length, 1);
    for _ in 0..14916 {
        apu.tick_cpu_cycle();
    }
    assert_eq!(apu.pulse1.length, 0);
}

#[test]
fn frame_irq_four_step_mode_and_status_read_clear() {
    let mut apu = test_apu();
    apu.write_register(0x4017, 0x00);
    for _ in 0..29828 {
        apu.tick_cpu_cycle();
    }
    assert!(apu.irq_line());
    let status = apu.read_status();
    assert_ne!(status & 0x40, 0);
    assert!(!apu.irq_line());
}

#[test]
fn five_step_mode_does_not_raise_frame_irq() {
    let mut apu = test_apu();
    apu.write_register(0x4017, 0x80);
    for _ in 0..50_000 {
        apu.tick_cpu_cycle();
    }
    assert!(!apu.irq_line());
}

#[test]
fn pulse_envelope_and_sweep_fields_affect_output() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF); // duty 50%, halt, constant volume 15
    apu.write_register(0x4001, 0x00);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08); // length = 254

    apu.tick_cpu_cycle(); // advances duty step 0 -> 1 (high)
    assert_eq!(apu.pulse1.output(), 15);

    // Decay mode: trigger then clock the envelope enough times.
    apu.write_register(0x4000, 0x0F); // duty 12.5%, constant off, period 15
    apu.write_register(0x4003, 0x08);
    apu.pulse1.clock_quarter();
    assert_eq!(apu.pulse1.envelope.decay, 15);
    apu.pulse1.clock_quarter();
    assert_eq!(apu.pulse1.envelope.decay, 15);
    apu.write_register(0x4000, 0x00); // envelope period 0
    apu.write_register(0x4003, 0x08); // trigger again
    apu.pulse1.clock_quarter(); // start -> decay 15, divider 0
    apu.pulse1.clock_quarter();
    assert_eq!(apu.pulse1.envelope.decay, 14);

    // Sweep negate decreases the period for pulse 1.
    apu.write_register(0x4002, 0x20);
    apu.write_register(0x4003, 0x01);
    apu.write_register(0x4001, 0x89); // enable, negate, shift 1
    let before = apu.pulse1.timer_period;
    apu.pulse1.clock_half();
    assert!(apu.pulse1.timer_period < before);
}

#[test]
fn envelope_loop_reloads_decay_and_sweep_shift_zero_is_not_muted() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0x20); // loop flag, constant off, period 0
    apu.write_register(0x4003, 0x08);
    for _ in 0..17 {
        apu.pulse1.clock_quarter();
    }
    assert!(apu.pulse1.envelope.decay > 0);

    apu.write_register(0x4015, 0x08);
    apu.write_register(0x400C, 0x20);
    apu.write_register(0x400F, 0x08);
    for _ in 0..17 {
        apu.noise.clock_quarter();
    }
    assert!(apu.noise.envelope.decay > 0);

    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x20);
    apu.write_register(0x4003, 0x08);
    apu.write_register(0x4001, 0x08); // negate, shift 0, sweep off
    assert!(!apu.pulse1.sweep_muted());
    apu.write_register(0x4001, 0x88);
    assert!(!apu.pulse1.sweep_muted());
}

#[test]
fn triangle_linear_counter_and_length_gate_output() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x04);
    apu.write_register(0x4008, 0xFF); // reload 127, keep reloading, halt length
    apu.write_register(0x400A, 0x10);
    apu.write_register(0x400B, 0x08); // length = 254
    apu.write_register(0x4017, 0x80); // immediate quarter/half
    assert_eq!(apu.triangle.linear_counter, 127);
    assert_eq!(apu.triangle.length, 254);

    for _ in 0..17 {
        apu.tick_cpu_cycle();
    }
    assert!(apu.triangle.output() > 0);
}

#[test]
fn noise_lfsr_steps_and_output_gates_on_length() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x08);
    apu.write_register(0x400C, 0x3F); // halt, constant volume 15
    apu.write_register(0x400E, 0x00); // short period, mode 0
    apu.write_register(0x400F, 0x08); // length = 254

    for _ in 0..100 {
        apu.tick_cpu_cycle();
    }
    assert_ne!(apu.noise.lfsr, 1);
    let _ = apu.noise.output();

    apu.write_register(0x4015, 0x00);
    assert_eq!(apu.noise.output(), 0);
}

#[test]
fn dmc_requests_dma_and_clears_status_on_4015_write() {
    let mut apu = test_apu();
    apu.write_register(0x4010, 0x0F);
    apu.write_register(0x4012, 0x00);
    apu.write_register(0x4013, 0x00); // length = 1
    apu.write_register(0x4015, 0x10);

    apu.tick_cpu_cycle();
    assert_eq!(apu.take_dma_request(), Some(0xC000));
    apu.dmc_dma_write(0x55);
    assert_eq!(apu.read_status() & 0x10, 0);

    // DMC IRQ is raised when the final byte is fetched with IRQ enabled.
    apu.write_register(0x4010, 0x8F);
    apu.write_register(0x4013, 0x00);
    apu.write_register(0x4015, 0x10);
    apu.tick_cpu_cycle();
    assert_eq!(apu.take_dma_request(), Some(0xC000));
    apu.dmc_dma_write(0x00);
    assert!(apu.irq_line());
    assert_ne!(apu.read_status() & 0x80, 0);
    assert!(apu.irq_line()); // reading $4015 does not clear the DMC IRQ
    apu.write_register(0x4015, 0x10);
    assert!(!apu.irq_line());

    // Clearing IRQ enable in $4010 also clears the DMC IRQ flag.
    apu.write_register(0x4010, 0x8F);
    apu.write_register(0x4013, 0x00);
    apu.write_register(0x4015, 0x10);
    apu.tick_cpu_cycle();
    assert_eq!(apu.take_dma_request(), Some(0xC000));
    apu.dmc_dma_write(0x00);
    assert!(apu.irq_line());
    apu.write_register(0x4010, 0x0F);
    assert!(!apu.irq_line());
}

#[test]
fn samples_follow_the_configured_rate_and_drain_empties_buffer() {
    let mut apu = Apu::new(10_000, 1_000);
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);

    for _ in 0..1000 {
        apu.tick_cpu_cycle();
    }
    let mut samples = Vec::new();
    apu.drain_audio(&mut samples);
    assert_eq!(samples.len(), 100);
    assert!(samples.iter().any(|&sample| sample != 0.0));

    let mut again = vec![0.25];
    apu.drain_audio(&mut again);
    assert_eq!(again, vec![0.25]);
}

#[test]
fn reset_clears_irq_and_buffered_audio() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    for _ in 0..1000 {
        apu.tick_cpu_cycle();
    }
    apu.frame_counter.irq = true;
    apu.reset();
    assert!(!apu.irq_line());
    assert_eq!(apu.read_status() & 0x7F, 0);
    let mut samples = Vec::new();
    apu.drain_audio(&mut samples);
    assert!(samples.is_empty());
}

#[test]
fn configure_resets_with_new_rate() {
    let mut apu = test_apu();
    apu.configure(10_000, 1_000);
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    for _ in 0..1000 {
        apu.tick_cpu_cycle();
    }
    let mut samples = Vec::new();
    apu.drain_audio(&mut samples);
    assert_eq!(samples.len(), 100);
    assert!(samples.iter().any(|&sample| sample != 0.0));
}

#[test]
fn audio_generation_is_deterministic() {
    fn render() -> Vec<f32> {
        let mut apu = Apu::new(10_000, 1_000);
        apu.write_register(0x4015, 0x0F);
        apu.write_register(0x4000, 0xBF);
        apu.write_register(0x4002, 0x10);
        apu.write_register(0x4003, 0x08);
        apu.write_register(0x4004, 0x7F);
        apu.write_register(0x4006, 0x20);
        apu.write_register(0x4007, 0x08);
        apu.write_register(0x4008, 0xFF);
        apu.write_register(0x400A, 0x30);
        apu.write_register(0x400B, 0x08);
        apu.write_register(0x400C, 0x3F);
        apu.write_register(0x400E, 0x03);
        apu.write_register(0x400F, 0x08);
        for _ in 0..2000 {
            apu.tick_cpu_cycle();
        }
        let mut samples = Vec::new();
        apu.drain_audio(&mut samples);
        samples
    }

    let first = render();
    let second = render();
    assert!(!first.is_empty());
    assert_eq!(first, second);
}

#[test]
fn audio_buffer_is_bounded_when_the_host_does_not_drain() {
    let mut apu = Apu::new(10_000, 1_000); // 2-second cap = 2000 samples
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    for _ in 0..40_000 {
        apu.tick_cpu_cycle(); // 4 seconds -> 4000 samples generated
    }
    let buffered = apu.buffered_samples();
    assert!(buffered > 0);
    assert!(
        buffered <= 2000,
        "audio buffer exceeded its cap: {buffered}"
    );
}

#[test]
fn state_validation_is_mode_aware_for_the_frame_counter() {
    let mut apu = Apu::new(1_789_773, 48_000);
    apu.frame_counter.cycles = 30_000; // valid only in 5-step mode
    assert!(!apu.is_valid_state());
    apu.frame_counter.mode5 = true;
    assert!(apu.is_valid_state());
    apu.frame_counter.cycles = 37_282;
    assert!(!apu.is_valid_state());
    apu.frame_counter.mode5 = false;
    apu.frame_counter.cycles = 29_829;
    assert!(apu.is_valid_state());
}

#[test]
fn pulse_trigger_resets_duty_phase_and_dmc_uses_delta_counter() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    apu.tick_cpu_cycle();
    assert_eq!(apu.pulse1.duty_step, 1);
    apu.write_register(0x4003, 0x08);
    assert_eq!(apu.pulse1.duty_step, 0);
    apu.write_register(0x4001, 0x00); // sweep reload flag set by $4001 write
    apu.pulse1.clock_half();
    assert!(!apu.pulse1.sweep_reload);
    apu.write_register(0x4003, 0x08);
    assert!(!apu.pulse1.sweep_reload);

    apu.write_register(0x4011, 0x40); // DMC direct load -> 64
    assert_eq!(apu.dmc.output_level, 64);
    apu.dmc.sample_buffer = Some(0xFF);
    apu.dmc.clock_output(); // loads 8 one-bits, clocks the first -> +2
    assert_eq!(apu.dmc.output_level, 66);
    for _ in 0..7 {
        apu.dmc.clock_output();
    }
    assert_eq!(apu.dmc.output_level, 80);

    apu.dmc.sample_buffer = Some(0x00);
    apu.dmc.clock_output(); // loads 8 zero bits, clocks the first -> -2
    assert_eq!(apu.dmc.output_level, 78);
    for _ in 0..7 {
        apu.dmc.clock_output();
    }
    assert_eq!(apu.dmc.output_level, 64);

    apu.write_register(0x4011, 0x7F);
    apu.dmc.sample_buffer = Some(0xFF);
    for _ in 0..8 {
        apu.dmc.clock_output();
    }
    assert_eq!(apu.dmc.output_level, 127);
    for _ in 0..8 {
        apu.dmc.sample_buffer = Some(0x00);
        for _ in 0..8 {
            apu.dmc.clock_output();
        }
    }
    assert_eq!(apu.dmc.output_level, 1);

    // A step that would leave 0..=127 is ignored (no clamp).
    apu.dmc.bits_remaining = 0;
    apu.dmc.output_level = 126;
    apu.dmc.sample_buffer = Some(0xFF);
    apu.dmc.clock_output();
    assert_eq!(apu.dmc.output_level, 126);
    apu.dmc.bits_remaining = 0;
    apu.dmc.output_level = 1;
    apu.dmc.sample_buffer = Some(0x00);
    apu.dmc.clock_output();
    assert_eq!(apu.dmc.output_level, 1);
}

#[test]
fn pulse_and_noise_timer_intervals_match_their_tables() {
    let mut apu = test_apu();
    apu.pulse1.timer = 0;
    apu.pulse1.timer_period = 10;
    for _ in 0..11 {
        apu.pulse1.clock_timer();
    }
    assert_eq!(apu.pulse1.duty_step, 1);

    apu.noise.timer = 0;
    apu.noise.timer_period = 4;
    for _ in 0..5 {
        apu.noise.clock_timer();
    }
    assert_eq!(apu.noise.lfsr, 0x2000);

    apu.dmc.timer = 0;
    apu.dmc.timer_period = 4;
    apu.dmc.bits_remaining = 0;
    apu.dmc.sample_buffer = Some(0xFF);
    for _ in 0..5 {
        apu.dmc.clock_timer();
    }
    assert_eq!(apu.dmc.bits_remaining, 6); // two bits after 5 CPU cycles
}

#[test]
fn direct_apu_deserialization_rebuilds_derived_fields() {
    let mut apu = Apu::new(10_000, 1_000);
    apu.write_register(0x4015, 0x01);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    let bytes = postcard::to_allocvec(&apu).expect("serialize apu");
    let mut loaded: Apu = postcard::from_bytes(&bytes).expect("deserialize apu directly");
    for _ in 0..40_000 {
        loaded.tick_cpu_cycle();
    }
    assert!(loaded.buffered_samples() > 0);
    assert!(
        loaded.buffered_samples() <= 2000,
        "cap not rebuilt after direct deserialization: {}",
        loaded.buffered_samples()
    );
    assert!(
        loaded.buffer.iter().any(|&sample| sample != 0.0),
        "filter coefficients not rebuilt after direct deserialization"
    );
}

#[test]
fn set_sample_rate_keeps_channel_state_and_discards_old_buffer() {
    let mut apu = test_apu();
    for _ in 0..1_000 {
        apu.tick_cpu_cycle();
    }
    let cycles = apu.frame_counter.cycles;
    let parity = apu.half_cycle_parity;
    let buffered = apu.buffered_samples();
    assert!(buffered > 0);

    apu.set_sample_rate(44_100);
    assert_eq!(apu.sample_rate, 44_100);
    assert_eq!(apu.buffered_samples(), 0);
    assert_eq!(apu.frame_counter.cycles, cycles);
    assert_eq!(apu.half_cycle_parity, parity);
    assert!(apu.timing_matches(Region::Ntsc, 44_100));

    // Same rate is a no-op.
    apu.set_sample_rate(44_100);
    assert_eq!(apu.sample_rate, 44_100);
}

#[test]
fn trigger_reloads_length_counter_even_when_not_zero() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x0F);

    // LENGTH_TABLE[3] = 2, LENGTH_TABLE[4] = 40.
    apu.write_register(0x4003, 0x18);
    assert_eq!(apu.pulse1.length, 2);
    apu.write_register(0x4003, 0x20);
    assert_eq!(apu.pulse1.length, 40, "pulse 1 retrigger while length != 0");

    apu.write_register(0x4007, 0x18);
    apu.write_register(0x4007, 0x20);
    assert_eq!(apu.pulse2.length, 40, "pulse 2 retrigger while length != 0");

    apu.write_register(0x400B, 0x18);
    apu.write_register(0x400B, 0x20);
    assert_eq!(
        apu.triangle.length, 40,
        "triangle retrigger while length != 0"
    );

    apu.write_register(0x400F, 0x18);
    apu.write_register(0x400F, 0x20);
    assert_eq!(apu.noise.length, 40, "noise retrigger while length != 0");
}

#[test]
fn dmc_address_wraps_from_ffff_to_8000() {
    let mut apu = test_apu();
    apu.dmc.current_address = 0xFFFF;
    apu.dmc.bytes_remaining = 2;
    apu.dmc.dma_write(0x00);
    assert_eq!(apu.dmc.current_address, 0x8000);
    assert_eq!(apu.dmc.bytes_remaining, 1);
    apu.dmc.dma_write(0x00);
    assert_eq!(apu.dmc.current_address, 0x8001);
}

#[test]
fn apu_state_v1_decodes_without_boxcar_and_v2_preserves_it() {
    let mut apu = test_apu();
    apu.write_register(0x4015, 0x0F);
    apu.write_register(0x4000, 0xBF);
    apu.write_register(0x4002, 0x10);
    apu.write_register(0x4003, 0x08);
    for _ in 0..5_000 {
        apu.tick_cpu_cycle();
    }
    assert!(apu.boxcar_count > 0);

    let v1 = ApuStateV1 {
        cpu_clock_hz: apu.cpu_clock_hz,
        sample_rate: apu.sample_rate,
        sample_accumulator: apu.sample_accumulator,
        half_cycle_parity: apu.half_cycle_parity,
        pulse1: apu.pulse1.clone(),
        pulse2: apu.pulse2.clone(),
        triangle: apu.triangle.clone(),
        noise: apu.noise.clone(),
        dmc: apu.dmc.clone(),
        frame_counter: apu.frame_counter.clone(),
        buffer: apu.buffer.clone(),
        hp_prev_input: apu.hp_prev_input,
        hp_prev_output: apu.hp_prev_output,
        lp_output: apu.lp_output,
    };
    let v1_bytes = postcard::to_allocvec(&v1).unwrap();
    let decoded_v1 = decode_state(1, &v1_bytes).unwrap();
    assert_eq!(decoded_v1.boxcar_sum, 0.0);
    assert_eq!(decoded_v1.boxcar_count, 0);
    assert_eq!(decoded_v1.sample_rate, apu.sample_rate);
    assert_eq!(decoded_v1.buffer.len(), apu.buffer.len());

    let v2_bytes = postcard::to_allocvec(&apu).unwrap();
    let decoded_v2 = decode_state(2, &v2_bytes).unwrap();
    assert_eq!(decoded_v2.boxcar_sum, apu.boxcar_sum);
    assert_eq!(decoded_v2.boxcar_count, apu.boxcar_count);
    assert_eq!(
        decode_state(3, &v2_bytes).unwrap_err(),
        crate::error::StateError::UnsupportedVersion(3)
    );
}
