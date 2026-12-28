// Display memory uses the same source / lighting keys as state/src/picture.rs.
// The web view keeps any grid imported from a real panel, without inventing
// hardware offsets from rescaled browser coordinates.
let pictures={},clockOffset=0,touchGrid=null,digits='',fineTargets=false;
let localPicture='';
try{
  const saved=localStorage.getItem(key+'.picture')||'';
  if(saved.length<2000000&&/^data:image\/jpeg;base64,[a-zA-Z0-9+/]+=*$/.test(saved))localPicture=saved;
}catch{}
el('backgroundFile').onchange=async e=>{
  const file=e.target.files?.[0];e.target.value='';
  if(!file)return;
  const url=URL.createObjectURL(file);
  try{
    if(!['image/png','image/jpeg','image/webp'].includes(file.type)||file.size>20*1024*1024)throw Error();
    const img=new Image();img.src=url;await img.decode();
    const canvas=document.createElement('canvas');
    canvas.width=840;canvas.height=480;
    const scale=Math.max(840/img.naturalWidth,480/img.naturalHeight);
    const w=img.naturalWidth*scale,h=img.naturalHeight*scale;
    canvas.getContext('2d').drawImage(img,(840-w)/2,(480-h)/2,w,h);
    localPicture=canvas.toDataURL('image/jpeg',0.86);
    try{localStorage.setItem(key+'.picture',localPicture);el('notice').textContent='Local background saved.'}
    catch{el('notice').textContent='Background available until the page closes.'}
    render();
  }catch{el('notice').textContent='Use a JPEG, PNG or WebP image up to 20 MB.'}
  finally{URL.revokeObjectURL(url)}
};
const pictureKeys=['black','picture_contrast','picture_step','chroma','hue','temp'];
const clockKeys=['time_year','time_month','time_day','time_hour','time_min'];
const pictureSource=()=>getPref('picture_source')-1<0?c.active_source():getPref('picture_source')-1;
const pictureName=()=>fields.picture_source.options[pictureSource()+1];
function pictureKey(k,source=pictureSource(),night=!!c.night()){
  const mode=pictureKeys.indexOf(k)<3?(night?'night':'day'):'both';
  return source+'.'+mode+'.'+k;
}
function validDisplay(s){
  const {pictures:p={},clock_offset:offset=0,touch_grid:grid=null}=s;
  if(!Number.isInteger(offset)||Math.abs(offset)>70000000||!p||typeof p!=='object'||Array.isArray(p))return false;
  if(grid!==null&&(!Array.isArray(grid)||grid.length!==16||s.calibration?.some(v=>v!==0)||
    grid.some(pair=>!Array.isArray(pair)||pair.length!==2||pair.some(n=>!Number.isInteger(n)||Math.abs(n)>24))))return false;
  return Object.entries(p).every(([key,value])=>{
    const [source,bank,id]=key.split('.');
    return /^[0-9]$/.test(source)&&pictureKeys.includes(id)&&key===pictureKey(id,Number(source),bank==='night')&&validPref(fields[id],value);
  });
}
const activeDimmer=()=>pictureKey('picture_step',c.active_source());
const displayStep=()=>pictures[activeDimmer()]??c.step();
const requestValue=()=>c.duty_for(displayStep());
function displaySet(v){
  if(Object.hasOwn(pictures,activeDimmer()))pictures[activeDimmer()]=Math.max(1,Math.min(48,v));
  else c.set_step(v);
}
const panelTime=()=>new Date(Date.now()+clockOffset*60000);
const timeNumbers=d=>[d.getFullYear(),d.getMonth()+1,d.getDate(),d.getHours(),d.getMinutes()];
const daysInMonth=(y,m)=>new Date(y,m,0).getDate();
function timeLimit(r){
  if(r.id!=='time_day')return r.max;
  const [y,m]=timeNumbers(panelTime());return daysInMonth(y,m);
}
function editTime(id,v){
  const base=new Date(),nums=timeNumbers(new Date(base.getTime()+clockOffset*60000));
  nums[clockKeys.indexOf(id)]=v;
  let [y,m,d,h,min]=nums;
  const time=new Date(y,m-1,Math.min(d,daysInMonth(y,m)),h,min,base.getSeconds(),base.getMilliseconds());
  clockOffset=Math.round((time-base)/60000);
}
const two=v=>String(v).padStart(2,'0');
function calendar(d,order){
  const [y,m,day]=timeNumbers(d);
  return order?(order===1?[day,m]:[m,day]).map(two).join('/')+'/'+y:'';
}
function clockText(d,style){
  const h=d.getHours(),m=two(d.getMinutes());
  return style===1?((h+11)%12+1)+':'+m+(h<12?' AM':' PM'):two(h)+':'+m;
}
function clockLabel(){
  const typ=getPref('clock');
  if(!typ)return '';
  const d=panelTime(),date=calendar(d,getPref('date_order'));
  let dial='';
  if(getPref('clock_style')){
    const hand=(degrees,length)=>'<line x1="20" y1="20" x2="20" y2="'+(20-length)+'" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" transform="rotate('+degrees+' 20 20)"/>';
    dial='<svg viewBox="0 0 40 40" width="36" height="36" aria-hidden="true"><circle cx="20" cy="20" r="19" fill="var(--tint)"/>'+hand(d.getMinutes()*6,15)+hand(d.getHours()*30+d.getMinutes()/2,10)+'</svg>';
  }
  const label='<span>'+clockText(d,typ)+(date?'<small>'+date+'</small>':'')+'</span>';
  return mb('clock',dial+label,'aria-label="Set date and time"');
}
function settingName(r){
  if(getPref('speaker_mode')!==1||!/^(dist|gain|lag)[0-3]$/.test(r.id))return r.label;
  return ['High left','High right','Mid left','Mid right'][+r.id.at(-1)];
}
function codeEditor(id){
  const keys=[1,2,3,4,5,6,7,8,9,'Erase',0,'Apply'];
  const grid=keys.map(n=>{
    const enabled=n==='Erase'?digits.length>0:n==='Apply'?digits.length===4:digits.length<4;
    return mb('key '+n,n,disabled(!enabled)+(n==='Apply'?' class="primary"':''));
  }).join('');
  const note='<div><p>Enter four digits</p><strong>'+digits.padEnd(4,'_')+'</strong><p>Saved code '+String(getPref(id)).padStart(4,'0')+'</p></div>';
  return frame(fields[id].label+' language code','<div class="codepage"><div class="codepad">'+grid+'</div>'+note+'</div>');
}
