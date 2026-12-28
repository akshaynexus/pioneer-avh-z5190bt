// The processor receives one independent WASM instance per audio context.
// Only settings cross the message port. Audio buffers never leave the browser.
function rustAudio(module, sampleRate) {
  const engine = new WebAssembly.Instance(module).exports;
  const base = engine.audio_buffer();
  const samples = new Float32Array(engine.memory.buffer, base, 256);
  engine.reset_all();
  function configure(settings) {
    settings.gains.forEach((value,i)=>engine.set_band(i,value));
    const b=settings.bass;
    engine.set_sub(b.enabled);
    engine.set_trim(b.level);
    engine.set_cutoff(b.index);
    engine.set_reversed(b.reversed);
    engine.set_delay(b.delay);
    engine.set_width(b.width);
    settings.scene.forEach((value,i)=>engine.speaker_field(i,value));
    if (!engine.audio_config(sampleRate,settings.bypass,settings.solo)) throw Error('Unsupported sample rate');
  }
  function process(inputs,outputs) {
    if (!inputs.length) {outputs.forEach(out=>out.fill(0));return}
    const l=inputs[0],r=inputs[1]||l;
    for(let i=0;i<l.length;i+=128){
      const n=Math.min(128,l.length-i);
      samples.set(l.subarray(i,i+n),0);
      samples.set(r.subarray(i,i+n),128);
      if (!engine.audio_process(n)) throw Error('Failed to process audio');
      outputs[0].set(samples.subarray(0,n),i);
      outputs[1].set(samples.subarray(128,128+n),i);
    }
  }
  return {configure,process};
}
if (typeof registerProcessor==='function') {
  class HeadUnitAudio extends AudioWorkletProcessor {
    constructor(options) {
      super();
      const config=options.processorOptions;
      this.dsp=rustAudio(config.module,sampleRate);
      this.dsp.configure(config.settings);
      this.port.onmessage=e=>this.dsp.configure(e.data);
    }
    process(inputs,outputs) {
      this.dsp.process(inputs[0],outputs[0]);
      return true;
    }
  }
  registerProcessor('avh-controls',HeadUnitAudio);
}
