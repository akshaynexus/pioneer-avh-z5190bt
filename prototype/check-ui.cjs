// Run with Playwright and its Chromium browser installed. No network or server.
const { chromium } = require(process.env.PLAYWRIGHT_CORE || 'playwright');
const path=require('node:path');
const fs=require('node:fs/promises');
const {pathToFileURL}=require('node:url');
const assert=require('node:assert/strict');
const address=pathToFileURL(path.resolve(__dirname, '../headunit.html')).href;
const wav=()=>{
  // A 200 Hz tone exercises the local file picker and filters.
  const b=Buffer.alloc(44+88200);
  b.write('RIFF');b.writeUInt32LE(b.length-8,4);b.write('WAVEfmt ',8);
  b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(1,22);
  b.writeUInt32LE(44100,24);b.writeUInt32LE(88200,28);
  b.writeUInt16LE(2,32);b.writeUInt16LE(16,34);b.write('data',36);b.writeUInt32LE(88200,40);
  for(let i=0;i<44100;i++)b.writeInt16LE(Math.round(Math.sin(i*400*Math.PI/44100)*4096),44+i*2);
  return {name:'demo.wav',mimeType:'audio/wav',buffer:b};
};
(async()=>{
 const browser=await chromium.launch({headless:true});
 try{
  for (const width of [840,728,600,475,360]){
   const page=await browser.newPage({viewport:{width,height:900},hasTouch:true,offline:true});
   const errors=[];
   page.on('pageerror',e=>errors.push(e.message));
   page.on('request',r=>{if(/^https?:/.test(r.url()))errors.push(r.url())});
   page.setDefaultTimeout(18000);
   if(width===475)await page.addInitScript(()=>Object.defineProperty(AudioContext.prototype,'audioWorklet',{get:()=>undefined}));
   await page.goto(address);
   const btn=action=>page.locator('[data-go="'+action+'"]');
   const tap=action=>width===840 ? btn(action).tap() : btn(action).click();
   async function layout(view){
    const dims=await page.evaluate(()=>{
     const unit=document.getElementById('unit');
     return {width:document.documentElement.scrollWidth,height:unit.offsetHeight,
       overflow:[...unit.querySelectorAll('button,.zone,section,.tool,.row')].filter(
        e=>e.scrollWidth>e.clientWidth+2||e.scrollHeight>e.clientHeight+2
       ).map(e=>[e.tagName,e.className,e.textContent,e.scrollWidth,e.clientWidth,e.scrollHeight,e.clientHeight])};
    });
    assert(dims.width<=width,view+' overflow '+JSON.stringify(dims));
    assert.deepEqual(dims.overflow,[],view+' '+width+' '+JSON.stringify(dims));
    if(width===840)assert.equal(dims.height,480);
    if(process.env.SCREENSHOTS && [360,840].includes(width))await page.locator('#unit').screenshot({path:path.join(process.env.SCREENSHOTS,view+width+'.png')});
   }
   await layout('sources');
   const palette=()=>page.evaluate(()=>[unit.classList.contains('night'),c.night(),c.step(),c.request()]);
   assert.deepEqual(await palette(),[true,0,48,100]);
   await tap('mode');assert.deepEqual(await palette(),[false,0,48,100]);
   await tap('mode');assert.deepEqual(await palette(),[true,0,48,100]);
   await tap('source 0');await layout('phone');
   await tap('back');await tap('sound');await layout('eq');
   await page.locator('#level-0-3').press('ArrowRight');
   assert.equal(await page.evaluate(()=>c.gain(0)),6);
   await tap('undo');
   await tap('level 0 3 1'); await tap('level 0 3 1');
   assert.equal(await page.evaluate(()=>c.gain(0)),8);
   await tap('undo'); await tap('band 2'); await tap('level 2 2 -1');await layout('fine');
   assert.deepEqual(await page.evaluate(()=>bands.slice(0,4).map(c.gain)),[6,6,4,6]);
   await tap('prev'); await tap('next'); await tap('quick'); await tap('slot 1');
   assert(await btn('flat').isDisabled());
   await tap('level 4 8 -1'); await tap('flat'); await tap('undo');
   await tap('bass');assert(await btn('trim 1').isDisabled());
   await tap('sub');await tap('trim 1');await tap('cutoff 1');await tap('width 1');
   await tap('phase');await tap('delay 1');await tap('solo');await layout('bass');
   const preset={enabled:true,index:6,hz:100,level:1,reversed:true,delay:1,width:105};
   assert.deepEqual(await page.evaluate(()=>bassSettings()),preset);
   assert.equal(await page.evaluate(()=>solo),true);
   await tap('reset-bass');assert.equal(await page.evaluate(()=>solo),false);
   await tap('undo');assert.deepEqual(await page.evaluate(()=>bassSettings()),preset);
   await tap('display');await tap('profile 1');await tap('dim 1'); await tap('contrast');
   await layout('display');
   await tap('max');assert.equal(await page.locator('#request').textContent(),'100 / 100');
   await page.locator('input[type=range]').press('ArrowLeft');
   assert.equal(await page.locator('#request').textContent(),'96 / 100');
   await tap('profile 1');assert.equal(await page.evaluate(()=>c.step()),15);
   await tap('home');await tap('edit');await tap('source 0');await tap('source 1');await tap('edit');await tap('source 0');await layout('home');
   await page.reload();assert.deepEqual(await page.evaluate(()=>[c.active_source(),c.source_at(0),c.slot(),c.gain(7),c.night(),c.step(),contrast]),[1,1,1,-2,1,15,true]);
   assert.deepEqual(await page.evaluate(()=>bassSettings()),preset);
   const download=page.waitForEvent('download');
   await page.locator('#saveSettings').click();
   const buffer=await fs.readFile(await (await download).path());
   assert.deepEqual(JSON.parse(buffer),await page.evaluate(()=>settings()));
   await tap('sound');await tap('slot 0');assert.equal(await page.evaluate(()=>c.gain(2)),4);
   const upload=b=>page.locator('#settingsFile').setInputFiles({name:'test.json',mimeType:'application/json',buffer:b});
   await upload(Buffer.from('null'));
   await page.waitForFunction(()=>document.querySelector('#notice').textContent.startsWith('Invalid'));
   assert.equal(await page.evaluate(()=>c.slot()),0);
   await upload(buffer);
   await page.waitForFunction(()=>document.querySelector('#notice').textContent==='Settings loaded');
   assert.deepEqual(await page.evaluate(()=>settings()),JSON.parse(buffer));
   await page.locator('#file').setInputFiles(wav());
   await page.waitForFunction(()=>document.querySelector('audio').readyState>=2);
   assert.equal(await page.evaluate(()=>audioBackend),width===475?'script':'worklet');
   assert.deepEqual(await page.evaluate(()=>settings().frequencies),[50,80,125,200,315,500,800,1250,2000,3150,5000,8000,12500]);
   await page.evaluate(async()=>{await player.play()});
   await page.waitForFunction(()=>player.currentTime>0.05);
   await tap('bass');await tap('solo');
   assert.equal(await page.evaluate(()=>JSON.parse(latestAudio).solo),true);
   await page.locator('#bypass').tap();assert.equal(await page.locator('#bypass').getAttribute('aria-pressed'),'true');
   assert.equal(await page.evaluate(()=>JSON.parse(latestAudio).solo),false);
   await page.locator('#bypass').tap();assert.equal(await page.locator('#bypass').getAttribute('aria-pressed'),'false');
   await tap('pref root');await tap('pref group sound');await tap('pref leaf stage');
   await tap('pref move balance 1');
   assert.equal(await page.evaluate(()=>JSON.parse(latestAudio).scene[10]),1);
   // Listen through the same processor as the worklet, without relying on a
   // host sound device. Hard-right in a flat scene must silence the left bus.
   assert.deepEqual(await page.evaluate(()=>{
     const dsp=rustAudio(moduleData,48000);
     const s=audioSettings();s.scene[10]=15;s.bass.enabled=false;s.bass.width=100;
     s.gains.fill(0);dsp.configure(s);
     const input=new Float32Array(257).fill(.5);
     const result=[new Float32Array(257),new Float32Array(257)];
     dsp.process([input,input],result);
     return result.map(v=>[Math.min(...v),Math.max(...v)]);
   }),[[0,0],[.5,.5]]);
   assert.equal(await page.evaluate(()=>el('fileName').textContent),'demo.wav');
   assert.deepEqual(errors,[]);console.log(width,'passed');
   await page.close();
  }
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
