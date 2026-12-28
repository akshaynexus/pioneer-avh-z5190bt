// File URL, offline Chromium, no connection to the car or another browser.
const {chromium}=require(process.env.PLAYWRIGHT_CORE||'playwright');
const path=require('node:path');
const {pathToFileURL}=require('node:url');
const fs=require('node:fs/promises');
const assert=require('node:assert/strict');
const catalog=require('../state/pages.json');
(async()=>{
 const browser=await chromium.launch({headless:true});
 try{
  for (const width of [840,728,600,475,360]){
   const p=await browser.newPage({viewport:{width,height:720},offline:true,hasTouch:true});
   const errors=[];p.on('pageerror',e=>errors.push(e.message));
   await p.goto(pathToFileURL(path.resolve(__dirname,'../headunit.html')).href);
   p.setDefaultTimeout(4000);
   const tap=async s=>p.locator('[data-go="pref '+s+'"]').click();
   await tap('root');
   async function view(name){
    const bad=await p.evaluate(()=>{
      const unit=document.getElementById('unit'),max=unit.getBoundingClientRect();
      const list=[];
      for(const node of unit.querySelectorAll('button,output,.zone,.menu,.categories,.pref-row,.pref-list,.preferences,header,h1,.notice')){
        if(!node.offsetWidth)continue;
        const r=node.getBoundingClientRect();
        if(r.top<max.top-1||r.left<max.left-1||r.right>max.right+1||r.bottom>max.bottom+1||
           node.scrollWidth>node.clientWidth+2||node.scrollHeight>node.clientHeight+2)
          list.push([node.className,node.textContent.slice(0,32),[node.scrollWidth,node.clientWidth,node.scrollHeight,node.clientHeight,r.top,r.bottom]]);
      }
      return list;
    });
    if(bad.length)errors.push([name,bad.slice(0,3)]);
    if(process.env.SCREENSHOTS&&[360,840].includes(width)&&['main','sound','stage','distances','timing','guide','picture','general','speaker_output','projection','touch','eq','theme'].includes(name)){
      await p.locator('#unit').screenshot({path:path.join(process.env.SCREENSHOTS,name+width+'.png')});
    }
   }
   await view('main');
   let pages=0,choices=0;
   for(const g of catalog){
    await tap('group '+g.id);
    await view(g.id);
    for(const sec of g.sections){
      await tap('leaf '+sec.id);pages++;
      await view(sec.id);
      for(const item of sec.rows){
       if(item.kind==='choice'||['slot','recipe'].includes(item.id)){
         await tap('open '+item.id);await view('choose '+item.id);choices++;
         await tap('back');
       }
      }
      await tap('back');
    }
    await tap('back');
   }
   await tap('group sound');await tap('leaf stage');await tap('pin stage');
   await tap('move balance 1');
   await tap('open seat');await tap('select seat 2');
   await tap('root');await tap('group tuning');await tap('leaf timing');await tap('toggle time_align');
   await tap('open distances');await tap('move dist0 -1');await tap('back');await tap('open delayview');
   assert.match(await p.locator('.preferences').textContent(),/0\.03 ms/);
   await tap('root');await tap('group visual');await tap('leaf theme');
   await tap('open accent');await tap('select accent 1');
   await tap('back');await tap('leaf touch');await tap('open calibrate');
   for(let i=0;i<4;i++)await p.locator('#target').tap();
   assert.match(await p.locator('h2').textContent(),/targets checked/);
   await tap('back');
   const s=await p.evaluate(()=>settings());
   assert.deepEqual(s.favorites,['stage']);assert.equal(s.details.dist0,99);
   assert.equal(s.details.balance,1);assert.equal(s.details.seat,2);assert.equal(s.details.accent,1);
   if(process.env.SCREENSHOTS&&width===840)await fs.writeFile(path.join(process.env.SCREENSHOTS,'panel-web.json'),JSON.stringify(s));
   await p.reload();assert.deepEqual(await p.evaluate(()=>settings()),s);
   await tap('root');await tap('group favorites');await tap('leaf stage');await tap('pin stage');await tap('root');
   await tap('group system');await tap('leaf reset');await tap('open reset_all');await tap('confirm reset_all');
   assert.deepEqual(await p.evaluate(()=>settings().details),{});
   if(errors.length){console.error(width,JSON.stringify(errors.slice(0,14)));process.exitCode=1}
   else console.log(width,pages,'settings pages and',choices,'option lists passed');
   await p.close();
  }
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
