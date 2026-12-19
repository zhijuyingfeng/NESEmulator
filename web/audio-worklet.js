// AudioWorklet processor that plays mono f32 samples sent from the main thread.
//
// The main thread posts Float32Array chunks (already scaled by the volume);
// the processor keeps a small ring buffer and outputs silence on underrun.

class NesAudioProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.capacity = Math.max(4096, Math.floor(sampleRate * 0.5));
    this.buffer = new Float32Array(this.capacity);
    this.readIndex = 0;
    this.writeIndex = 0;
    this.count = 0;
    this.volume = 1;
    this.port.onmessage = (event) => {
      const samples = event.data;
      if (samples && samples.clear) {
        this.count = 0;
        this.readIndex = 0;
        this.writeIndex = 0;
        return;
      }
      if (samples && typeof samples.volume === 'number') {
        this.volume = samples.volume;
        return;
      }
      if (!samples || samples.length === 0) {
        return;
      }
      const overflow = this.count + samples.length - this.capacity;
      if (overflow > 0) {
        this.readIndex = (this.readIndex + overflow) % this.capacity;
        this.count -= overflow;
      }
      for (let i = 0; i < samples.length; i++) {
        this.buffer[this.writeIndex] = samples[i];
        this.writeIndex = (this.writeIndex + 1) % this.capacity;
      }
      this.count += samples.length;
    };
  }

  process(_inputs, outputs) {
    const channel = outputs[0] && outputs[0][0];
    if (!channel) {
      return true;
    }
    let i = 0;
    const volume = this.volume;
    for (; i < channel.length && this.count > 0; i++) {
      channel[i] = this.buffer[this.readIndex] * volume;
      this.readIndex = (this.readIndex + 1) % this.capacity;
      this.count--;
    }
    for (; i < channel.length; i++) {
      channel[i] = 0;
    }
    return true;
  }
}

registerProcessor('nes-audio', NesAudioProcessor);
