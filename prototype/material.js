// Material Symbols Rounded. Only these glyphs are embedded in the offline build.
const glyphs={menu:'e8b8',star:'f09a',home:'e5c3',sound:'e01d',bass:'e32d',display:'eb97',day:'e518',night:'e51c',
  plus:'e145',minus:'e15b',previous:'e5cb',next:'e5cc',undo:'e166',edit:'f097',check:'e876',
  phone:'e1c4',nav:'e55d',bt:'e1a7',fm:'e03e',usb:'e1e0',aux:'f01f',music:'e405',contrast:'eb37',
  reset:'f053',back:'e5c4',wifi:'e648',tune:'e429',bands:'e1b8'};
const icon=k=>`<i class="ic" aria-hidden="true">&#x${glyphs[k]};</i>`;
function nav(){
  const returning=page!=='menu'&&level.length;
  return '<nav aria-label="Main">'+['home','sound','bass','display','menu'].map((p,i)=>p==='menu'&&returning?button('pref return',icon('back')+'Back','aria-label="Back to settings"'):button(p==='menu'?'pref root':p,icon(p)+['Sources','Equalizer','<span>Sub<span class="long">woofer</span></span>','Display','Settings'][i],
      (page===p||page==='phone'&&p==='home')?'aria-current="page"':'')).join('')+'</nav>';
}
function toolbar(eq){
  const seg=slots.map(i=>button('slot '+i,'AB'[i],press(c.slot()===i)+' aria-label="Preset '+'AB'[i]+'"')).join('');
  return `<div class="tools"><span class="hint">Preset</span><div class="seg">${seg}</div>
   ${eq?button('flat','Flat',disabled(!bands.some(c.gain))):''}${button('undo',icon('undo')+'<span class="long">Undo</span>','aria-label="Undo"'+disabled(!c.undo_ready()))}</div>`;
}
function chart(){
  const x=i=>50+100*i,y=i=>70-c.gain(i)*4.5;
  const parts=bands.map(i=>i?`C${x(i)-50} ${y(i-1)} ${x(i)-50} ${y(i)} ${x(i)} ${y(i)}`:`M50 ${y(i)}`);
  const guides=[16,70,124].map(v=>`<path d="M50 ${v}h1200" stroke="var(--edge)" stroke-width="${v===70?1.5:1}" vector-effect="non-scaling-stroke" />`).join('');
  return `<div class="plot" role="group" aria-label="Select a frequency for precise adjustment">
    <svg viewBox="0 0 1300 140" preserveAspectRatio="none" aria-hidden="true">${guides}<path d="${parts.join(' ')}" stroke="var(--key)" stroke-width="3" fill="none" vector-effect="non-scaling-stroke"/></svg>
    ${bands.map(i=>button('band '+i,`<span class="dot" style="--y:calc((100% - 38px) * ${y(i)/140})"></span><span class="freq">${hz(i)}</span>`,press(fine&&i===band)+` aria-label="${c.hz(i)} Hz, ${c.gain(i)} dB"`)).join('')}</div>`;
}
function slider(id,name,min,max,step,value,off=false){
  return `<div class="slider" style="--at:${100*(value-min)/(max-min)}%"><input type="range" id="${id}" aria-label="${name}" min="${min}" max="${max}" step="${step}" value="${value}"${disabled(off)}></div>`;
}
function zone(key,name,min,max,increment,value,printed,low,high,off=false){
  const id=key.replaceAll(' ','-');
  const move=d=>button(key+' '+d,icon(d>0?'plus':'minus'),`aria-label="${d>0?'Raise':'Lower'} ${name}"`+disabled(off||(d<0?low:high)));
  return `<div class="zone ${off?'off':''}"><label for="${id}">${name}</label>${move(-1)}${slider(id,name,min,max,increment,value,off)}${move(1)}<output for="${id}">${printed}</output></div>`;
}
function equalize(a,b,name){
  const v=bands.slice(a,b+1).map(c.gain),current=c.group(a,b);
  return zone(`level ${a} ${b}`,name,-12,12,2,current,db(current)+' dB',v.includes(-12),v.includes(12));
}
function sound(){
  const adjust=fine?`<div class="select">${button('prev',icon('previous'),'aria-label="Previous band"'+disabled(band===0))}${c.hz(band).toLocaleString('en-US')} Hz${button('next',icon('next'),'aria-label="Next band"'+disabled(band===12))}</div>${equalize(band,band,'Gain')}`:groups.map(args=>equalize(...args)).join('');
  return `<section class="sound" aria-label="Equalizer"><header><h1>Equalizer</h1>${toolbar(true)}</header>${chart()}
    <div class="tuners">${adjust}</div><div class="bottom">${button(fine?'quick':'fine',fine?icon('tune')+'Quick controls':icon('bands')+'Adjust 13 bands','class="text"')}</div></section>`;
}
function bass(){
  const b=bassSettings(),off=!b.enabled;
  return `<section class="bass" aria-label="Subwoofer and stereo width"><header>
    ${button('sub','Subwoofer<i class="switch"></i>','class="title-switch" role="button" '+press(b.enabled))}${toolbar(false)}</header>
    <div class="tuners">
      ${zone('cutoff','Crossover',0,10,1,b.index,b.hz+' Hz',!b.index,b.index===10,off)}
      ${zone('trim','Level',-24,10,1,b.level,db(b.level)+' dB',b.level===-24,b.level===10,off)}
      ${zone('delay','Delay',0,140,1,b.delay,(b.delay*25/343).toFixed(2)+' ms',!b.delay,b.delay===140,off)}
      ${zone('width','Width',0,150,5,b.width,b.width+'%',!b.width,b.width===150)}
    </div><div class="bottom">
      ${button('phase','Phase '+(b.reversed?'180°':'0°'),press(b.reversed)+disabled(off))}
      ${button('solo','Solo sub',press(solo)+disabled(off||bypass))}
      ${button('reset-bass',icon('reset')+'Reset','aria-label="Reset subwoofer and stereo width"')}
    </div></section>`;
}
function display(){
  return `<section class="display" aria-label="Display"><header><h1>Display</h1><div class="seg">${button('profile 0',icon('day')+'Day',press(!c.night()))}${button('profile 1',icon('night')+'Night',press(c.night()))}</div></header>
    <div class="levels"><div class="readout"><div><small>Brightness</small><strong id="level">${displayStep()} <em>/ 48</em></strong></div><div><small>Backlight request</small><span id="request">${requestValue()} / 100</span></div></div>
    <div class="dimmer">${button('dim -1',icon('minus'),'aria-label="Dimmer"'+disabled(displayStep()===1))}${slider('range','Brightness',1,48,1,displayStep())}${button('dim 1',icon('plus'),'aria-label="Brighter"'+disabled(displayStep()===48))}</div></div>
    ${button('contrast',icon('contrast')+'<span>High contrast</span><i class="switch"></i>','class="setting" '+press(contrast))}
    <div class="setting">${icon('day')}<span>Daylight</span>${button('max','Set maximum','class="primary"')}</div></section>`;
}
function home(){
  const title=edit?(first<0?'Move a source':'Swap with…'):'Audio sources';
  const tiles=positions.map(i=>{
    const id=c.source_at(i), on=edit?first===i:c.active_source()===id;
    return button('source '+i,`<span class="symbol" data-id="${id}">${icon(images[id])}${on?'<span class="tick">'+icon('check')+'</span>':''}</span>${names[id]}`,'class="source" '+press(on));
  }).join('');
  return `<section aria-label="Sources"><header><h1>${title}</h1><div class="tools"><span id="clock">${clockLabel()}</span>${button('mode',icon(darkPalette()?'day':'night'),'aria-label="Switch light and dark themes"')}${button('edit',edit?icon('check')+'Done':icon('edit')+'Edit')}</div></header><div class="sources ${edit?'edit':''}">${tiles}</div></section>`;
}
function phone(){
  return `<section class="phone"><header>${button('back',icon('back'),'aria-label="Back to sources"')}<h1>${names[c.active_source()]}</h1></header>
    <div class="state">${icon('wifi')}<h2>Wireless receiver offline</h2><p>Pairing requires a compatible receiver. This preview runs on your device.</p></div>
    <div class="bottom">${button('sound-link',icon('sound')+'Equalizer','class="tonal"')}${button('display-link',icon('day')+'Display','class="tonal"')}</div></section>`;
}
