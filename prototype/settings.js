// Shared settings descriptions live in state/pages.json. Only validated indices
// and numbers survive export. Pairing data never enters this UI file.
const sections=catalog.flatMap(g=>g.sections), category=Object.fromEntries(catalog.map(g=>[g.id,g]));
const leaves=Object.fromEntries(sections.map(p=>[p.id,p]));
const fields=Object.fromEntries(sections.flatMap(p=>p.rows).map(r=>[r.id,r]));
const profiles=['Super Bass','Powerful','Todoroki','Vocal','Flat'];
let details={},favorites=[],calibration=[0,0,0,0],level=[],sampleTaps=[];
const soundKeys=new Set(['sound','tuning','spatial'].flatMap(k=>category[k].sections.flatMap(p=>p.rows.map(r=>r.id))).filter(id=>!['beep','monitor_db','monitor_mute'].includes(id)));
let savedSound=null;
function captureSound(){
  const {curves,bass,now}=settings();
  return {curves,bass,now,details:Object.fromEntries(Object.entries(details).filter(([k])=>soundKeys.has(k)))};
}
function soundStatus(){
  if(!savedSound)return 'Empty';
  const current=captureSound();
  for(const field of ['curves','bass','now','details']){
    const normalize=v=>v&&typeof v==='object'?(Array.isArray(v)?v.map(normalize):Object.entries(v).sort(([a],[b])=>a.localeCompare(b))):v;
    if(JSON.stringify(normalize(current[field]))!==JSON.stringify(normalize(savedSound[field])))return 'Changes since save';
  }
  return 'Saved';
}
function getPref(key){
  if(key==='stereo_width')return c.width();
  if(clockKeys.includes(key))return timeNumbers(panelTime())[clockKeys.indexOf(key)];
  if(pictureKeys.includes(key)){
    const setting=pictures[pictureKey(key)];
    if(setting!=null)return setting;
    if(key==='picture_step')return c.step();
  }
  return details[key]??fields[key]?.initial??0;
}
const darkPalette=()=>getPref('theme_mode')===0||(getPref('theme_mode')===2&&!!c.night());
const validPref=(r,v)=>r&&Number.isInteger(v)&&(
  r.kind==='choice'&&v>=0&&v<r.options.length||
  r.kind==='toggle'&&(v===0||v===1)||
  r.kind==='range'&&v>=r.min&&v<=r.max&&(v-r.min)%r.step===0);
function validDetails(s){
  const {details:d={},favorites:f=[],calibration:cal=[0,0,0,0]}=s;
  return !!d&&typeof d==='object'&&!Array.isArray(d)&&Object.entries(d).every(([k,v])=>k!=='stereo_width'&&k!=='picture_step'&&!clockKeys.includes(k)&&validPref(fields[k],v))
    &&Array.isArray(f)&&f.length<=12&&new Set(f).size===f.length&&f.every(k=>typeof k==='string'&&Object.hasOwn(leaves,k))
    &&Array.isArray(cal)&&cal.length===4&&cal.every(n=>Number.isInteger(n)&&Math.abs(n)<=48);
}
function setPref(k,v){
  const r=fields[k];
  if(!validPref(r,v))return;
  if(k==='seat'&&v===4&&getPref('speaker_mode')===1)return;
  if(k==='speaker_mode'&&v===1&&getPref('seat')===4)delete details.seat;
  if(['key_r','key_g','key_b'].includes(k))setPref('illumination',7);
  if(k==='stereo_width'){c.set_width(v);return}
  if(pictureKeys.includes(k)){pictures[pictureKey(k)]=v;return}
  if(clockKeys.includes(k)){editTime(k,v);return}
  if(v===r.initial)delete details[k];else details[k]=v;
}
const timeText=min=>[Math.floor(min/60),min%60].map(v=>String(v).padStart(2,'0')).join(':');
function schedule(){
  if(getPref('trigger')!==1)return;
  const start=getPref('sunset'),end=getPref('sunrise'),d=panelTime(),t=d.getHours()*60+d.getMinutes();
  if(start!==end)c.set_night(+(start<end?t>=start&&t<end:t>=start||t<end));
}
setInterval(()=>{
  if(el('clock')&&!el('clock').contains(document.activeElement))el('clock').innerHTML=clockLabel();
  const old=c.night();schedule();
  const clockPage=page==='menu'&&['date_time','set_clock'].includes(level.at(-1)?.[1]);
  if(old!==c.night()||(clockPage&&!unit.querySelector(':active')))render();
},10000);
const menuIcon=hex=>`<i class="ic" aria-hidden="true">&#x${hex};</i>`;
const mb=(cmd,body,atts='')=>button('pref '+cmd,body,atts);
function grid(list,cmd){
  const rows=Math.ceil(list.length/2);
  return `<div class="categories ${rows>4?'compact':''}" style="--rows:${rows}">${list.map(p=>mb(cmd+' '+p.id,
    menuIcon(p.icon)+`<span>${p.title}${p.summary?'<small>'+p.summary+'</small>':''}</span>`)).join('')}</div>`;
}
function frame(title,body,actions='',note=''){
  return `<section class="menu" aria-label="${title}"><header>${level.length?mb('back',icon('back'),'aria-label="Go back"'):''}<h1>${title}</h1>${actions}</header>${body}${note?'<p class="notice">'+note+'</p>':''}</section>`;
}
function formatted(r,v){
  if(r.kind==='choice')return r.options[v];
  if(r.unit==='code')return String(v).padStart(4,'0');
  if(r.unit==='clock')return timeText(v);
  if(r.unit==='0.1ms')return (v/10).toFixed(1)+' ms';
  return (r.unit==='dB'?db(v):v)+(r.unit&&r.unit!=='%'?' ':'')+r.unit;
}
function delayCm(i){
  const count=c.sub()?5:4,d=range(count).map(j=>getPref('dist'+j));
  return !getPref('time_align')||i>=count?0:Math.max(...d)-d[i];
}
function prefRow(r){
  const id=r.id,v=getPref(id),name=settingName(r),label='<span>'+name+'</span>';
  const blocked=['center_db','height_db','surround_db','joc_layout'].includes(id)&&getPref('atmos_mode')?'Local playback off':
    id==='height_db'&&getPref('joc_layout')?'Select 5.1.4':
    ['pcm_left','pcm_right'].includes(id)&&getPref('time_align')?'Turn alignment off':
    id==='pcm_hp'&&(c.sub()||getPref('front_hp')>=2||getPref('rear_hp')>=2)?'Use full range':
    id.startsWith('pcm_')&&id!=='pcm_reset'&&getPref('speaker_mode')?'Standard mode only':
    ['rear_output','fader'].includes(id)&&getPref('speaker_mode')?'Standard mode only':'';
  if(blocked)return '<div class="pref-row">'+label+'<small>'+blocked+'</small></div>';
  if(r.kind==='toggle'||id==='contrast'){
    const on=id==='contrast'?contrast:v;
    return mb('toggle '+id,label+'<i class="switch"></i>','class="pref-row" '+press(on));
  }
  if(r.kind==='range'&&r.unit!=='code'){
    const move=d=>mb('move '+id+' '+d,icon(d>0?'plus':'minus'),`aria-label="${d>0?'Increase':'Decrease'} ${name}"`+disabled(!validPref(r,v+d*r.step)||v+d*r.step>timeLimit(r)));
    return `<div class="zone"><label for="opt-${id}">${name}</label>${move(-1)}${slider('opt-'+id,name,r.min,timeLimit(r),r.step,v)}${move(1)}<output for="opt-${id}">${formatted(r,v)}</output></div>`;
  }
  let value=r.kind==='choice'?formatted(r,v):r.caption;
  if(id==='snapshot')value=soundStatus();
  if(id==='wallpaper_input')return mb('open wallpaper_input',label+'<small>'+(localPicture?'Replace':'Choose file')+'</small>'+icon('next'),'class="pref-row"');
  if(['home_background','av_background'].includes(id)&&v===3&&!localPicture)value='Select image first';
  if(r.unit==='code')value=formatted(r,v);
  if(id==='local_time')value=calendar(panelTime(),getPref('date_order')||1)+'  '+clockText(panelTime(),getPref('clock')||2);
  if(id==='picture_source'&&!v)value='Current · '+pictureName();
  if(id==='display'&&level.at(-1)?.[1]==='source_picture')value=c.night()?'Night':'Day';
  if(id==='guide_default'&&['near','far','horizon','shift'].every(k=>details[k]==null))value='Default';
  if(id==='load_audio'&&!savedSound)value='Save first';
  if(id==='slot')value='AB'[c.slot()];
  if(id==='subwoofer')value=c.sub()?db(c.trim())+' dB':'Off';
  if(id==='carplay'||id==='android'||id==='wifi_status')value='Offline';
  if(id.startsWith('lag')){
    const i=+id[3],pcm=i<4&&!getPref('time_align')&&!getPref('speaker_mode')?getPref(i%2?'pcm_right':'pcm_left')/10:0;
    value=(delayCm(i)*10/343+(i===2||i===3?getPref('rear_lag'):0)+pcm).toFixed(2)+' ms';
  }
  if(r.kind==='read')return `<div class="pref-row">${label}<small>${value}</small></div>`;
  return mb('open '+id,label+'<small>'+value+'</small>'+icon('next'),'class="pref-row"'+disabled(id==='load_audio'&&!savedSound||id==='undo'&&!c.undo_ready()));
}
function menu(){
  const [type,id]=level.at(-1)||[];
  if(type==='code')return codeEditor(id);
  if(type==='group'&&id==='favorites'){
    const list=favorites.map(i=>leaves[i]);
    return frame('Favorites',list.length?grid(list,'leaf'):'<div class="empty">'+icon('star')+'<h2>No favorites yet</h2><p>Tap the star on a settings page to pin it here.</p></div>');
  }
  if(type==='group')return frame(category[id].title,grid(category[id].sections,'leaf'));
  if(type==='leaf'){
    const p=leaves[id],pin=favorites.includes(id),full=favorites.length>=12&&!pin;
    const top=mb('pin '+id,icon('star'),press(pin)+' class="pin" aria-label="'+(pin?'Unpin':'Pin')+' this page"'+disabled(full));
    let demo='';
    if(id==='keys')demo='<canvas id="sample" width="580" height="35" aria-label="Custom key color"></canvas>';
    if(id==='picture'||id==='guide')demo='<canvas id="sample" width="580" height="240" aria-label="'+(id==='picture'?'Picture adjustment test strip':'Parking guide illustration')+'"></canvas>';
    const name=id==='picture'?'Picture · '+pictureName()+' · '+(c.night()?'Night':'Day'):p.title;
    const note=id==='wallpaper'?'Images stay in this browser. They are excluded from exported settings.':id==='atmos'||id==='joc_render'?'Export these settings to use with the native player. Browser audio is stereo.':p.note;
    return frame(name,`<div class="pref-list ${id}">${demo}<div class="preferences">${p.rows.map(prefRow).join('')}</div></div>`,top,full?'12 favorites saved. Unpin one to add another.':note);
  }
  if(type==='choose'){
    const options=id==='recipe'?profiles:id==='slot'?['A','B']:id==='seat'&&getPref('speaker_mode')?fields[id].options.slice(0,-1):fields[id].options;
    const selected=id==='recipe'?-1:id==='slot'?c.slot():getPref(id);
    return frame(fields[id].label,`<div class="categories choices ${options.length>8?'compact':''}" style="--rows:${Math.ceil(options.length/2)}">${options.map((name,i)=>mb('select '+id+' '+i,name+(selected===i?icon('check'):''),press(selected===i))).join('')}</div>`);
  }
  if(type==='confirm'){
    const [title,detail,button]=({
      reset_picture:['Clear this source?','Day and night overrides for this source will be removed.','Clear'],
      save_audio:['Replace saved sound?','This saves both presets and speaker tuning.','Replace'],
      load_audio:['Load saved sound?','You will lose unsaved adjustments to both presets and speaker tuning.','Load'],
      reset_all:['Reset local settings?','Both presets, saved sound, favorites and local adjustments will reset.','Reset']
    })[id]||['Reset local settings?','This group will return to its defaults. Saved sound will be kept.','Reset'];
    return frame(fields[id].label,`<div class="empty"><h2>${title}</h2><p>${detail}</p><div>${mb('done','Cancel','class="text"')}${mb('confirm '+id,button,'class="primary"')}</div></div>`);
  }
  if(type==='cal'){
    const points=fineTargets?range(16).map(i=>[13+25*(i%4),14+24*Math.floor(i/4)]):[[13,18],[87,18],[87,82],[13,82]];
    const [x,y]=points[sampleTaps.length]||[];
    return frame('Touch calibration',sampleTaps.length===points.length?
      `<div class="empty"><h2>${points.length} targets checked</h2><p>Largest offset · ${Math.round(Math.max(...sampleTaps))} px</p><p>Calibration is saved only by the native touchscreen.</p>${mb('done','Done','class="primary"')}</div>`:
      `<div class="target-test"><button type="button" id="target" style="left:${x}%;top:${y}%" aria-label="Touch target ${sampleTaps.length+1}">${menuIcon('e3b4')}</button></div>`,'','Tap the center of each target · '+sampleTaps.length+' / '+points.length);
  }
  return frame('Settings',grid([...catalog,{title:'Favorites',id:'favorites',icon:'f09a',summary:'Pinned settings pages'}],'group'));
}
function menuAction([cmd,id,num]){
  page='menu';first=-1;edit=false;
  if(cmd==='return')return;
  if(cmd==='root'){level=[];return}
  if(cmd==='clock'){level=[['leaf','date_time']];return}
  if(cmd==='key'){
    if(id==='Erase')digits=digits.slice(0,-1);
    else if(id==='Apply'&&digits.length===4){setPref(level.at(-1)[1],Number(digits));level.pop();digits=''}
    else if(/^[0-9]$/.test(id)&&digits.length<4)digits+=id;
    return;
  }
  if(cmd==='back'||cmd==='done'){level.pop();return}
  if(cmd==='pin'){
    const i=favorites.indexOf(id);
    if(i>=0)favorites.splice(i,1);else if(favorites.length<12)favorites.push(id);return;
  }
  if(cmd==='group'||cmd==='leaf'){level.push([cmd,id]);return}
  if(cmd==='toggle'){if(id==='contrast')contrast=!contrast;else setPref(id,1-getPref(id));return}
  if(cmd==='move'){setPref(id,getPref(id)+Number(num)*fields[id].step);return}
  if(cmd==='select'){
    if(id==='recipe')c.recipe(+num);else if(id==='slot')c.select_slot(+num);else setPref(id,+num);
    level.pop();if(id==='recipe'){page='sound';fine=false}return;
  }
  if(cmd==='confirm'){
    function clear(group){category[group].sections.forEach(p=>p.rows.forEach(r=>delete details[r.id]))}
    if(id==='reset_picture')for(const k of Object.keys(pictures))if(k.startsWith(pictureSource()+'.'))delete pictures[k];
    if(id==='save_audio')savedSound=captureSound();
    if(id==='load_audio'&&savedSound){
      const keep=Object.fromEntries(Object.entries(details).filter(([k])=>!soundKeys.has(k)));
      restore({...settings(),...savedSound,details:{...keep,...savedSound.details}});
    }
    if(id==='reset_audio'||id==='reset_all'){
      for(const k of soundKeys)delete details[k];
      const slot=c.slot();
      slots.forEach(i=>{c.select_slot(i);c.flatten();c.reset_bass();c.clear_undo()});
      c.select_slot(slot);
    }
    if(id==='reset_screen'||id==='reset_all'){
      clear('visual');pictures={};touchGrid=null;contrast=false;calibration=[0,0,0,0];c.set_night(1);c.set_step(14);c.set_night(0);c.set_step(48);
    }
    if(id==='reset_all'){c.reset_all();clockOffset=0;savedSound=null;details={};favorites=[];fine=false;level=[]}
    else level.pop();
    return;
  }
  if(cmd!=='open')return;
  if(id==='source_picture'&&level.at(-1)?.[1]==='camera_view')setPref('picture_source',7);
  if(leaves[id]){
    const found=level.findIndex(([type,key])=>type==='leaf'&&key===id);
    if(found>=0)level.length=found+1;
    else level.push(['leaf',id]);
    return;
  }
  if(fields[id]?.unit==='code'){digits='';level.push(['code',id]);return}
  if(fields[id]?.kind==='choice'||id==='slot'||id==='recipe'){level.push(['choose',id]);return}
  switch(id){
    case 'android':case 'carplay':c.choose_source(+(id==='android'));page='phone';break;
    case 'restore_space':c.set_width(100);for(const k of ['space','seat','rear_lag'])delete details[k];break;
    case 'pcm_reset':for(const k of ['pcm_hp','pcm_shape','pcm_slope','pcm_left','pcm_right'])delete details[k];break;
    case 'display':page='display';break;
    case 'equalizer':page='sound';break;
    case 'subwoofer':page='bass';break;
    case 'undo':c.undo();break;
    case 'copy':c.copy_slot();break;
    case 'center':['fader','balance','seat','space'].forEach(k=>delete details[k]);break;
    case 'wallpaper_input':el('backgroundFile').click();break;
    case 'sync_clock':clockOffset=0;break;
    case 'guide_default':for(const k of ['near','far','horizon','shift'])delete details[k];break;
    case 'reset_picture':level.push(['confirm',id]);break;
    case 'fine_cal':case 'calibrate':fineTargets=id==='fine_cal';sampleTaps=[];level.push(['cal']);break;
    case 'reset_cal':touchGrid=null;calibration=[0,0,0,0];break;
    case 'save_audio':if(!savedSound){savedSound=captureSound();break}level.push(['confirm',id]);break;
    case 'load_audio':case 'reset_audio':case 'reset_screen':case 'reset_all':level.push(['confirm',id]);break;
  }
}
unit.addEventListener('click',e=>{
  const button=e.target.closest('#target');
  if(!button)return;
  const r=button.getBoundingClientRect();
  sampleTaps.push(e.detail?Math.hypot(e.clientX-r.x-r.width/2,e.clientY-r.y-r.height/2):0);render();
});
function drawSamples(id,v){
  const el=document.getElementById('sample');
  if(!el)return;
  const ctx=el.getContext('2d'),val=k=>id===k?v:getPref(k),w=el.width,h=el.height;
  if(level.at(-1)?.[1]==='keys'){
    ctx.fillStyle='rgb('+['key_r','key_g','key_b'].map(val).join(',')+')';
    ctx.fillRect(0,0,w,h);
  }else if(level.at(-1)?.[1]==='guide'){
    ctx.fillStyle='#252932';ctx.fillRect(0,0,w,h);
    const a=val('far')/200,b=val('near')/200,c=.5+val('shift')/100,top=val('horizon')/100;
    ctx.lineWidth=5;ctx.lineCap='round';
    for(let i=0;i<3;i++){
      const x=j=>w*(a+(b-a)*j/3),y=j=>h*(top+(.94-top)*j/3);
      ctx.strokeStyle=['#71e696','#ffe36c','#ff8277'][i];
      ctx.beginPath();ctx.moveTo(c*w-x(i),y(i));ctx.lineTo(c*w+x(i),y(i));ctx.lineTo(c*w+x(i+1),y(i+1));ctx.moveTo(c*w-x(i),y(i));ctx.lineTo(c*w-x(i+1),y(i+1));ctx.stroke();
    }
  }else{
    const colors=[0x1a1a1a,0x626262,0xbfbfbf,0xf8f8f8,0xf6b922,0x28ab68,0x157ff1,0xe04550];
    colors.forEach((color,i)=>{
      ctx.fillStyle='#'+c.picture(color,val('black'),val('picture_contrast'),val('chroma'),val('hue'),val('temp')).toString(16).padStart(6,'0');
      ctx.fillRect(i*w/8,0,w/8+1,h);
    });
  }
}
