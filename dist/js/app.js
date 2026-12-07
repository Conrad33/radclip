const $=s=>document.querySelector(s);
const T=window.__TAURI__,invoke=T.core.invoke,win=T.window.getCurrentWindow();
const v=$('#v'),P=$('#player'),prog=$('#prog'),played=$('#played'),hov=$('#hov'),knob=$('#knob'),tip=$('#tip'),timeEl=$('#time'),list=$('#items'),menu=$('#menu'),vol=$('#vol');
const S={get(k,d){try{const x=localStorage.getItem('fp.'+k);return x==null?d:JSON.parse(x)}catch(e){return d}},set(k,x){try{localStorage.setItem('fp.'+k,JSON.stringify(x))}catch(e){}}};
const RATES=[0.25,0.5,0.75,1,1.25,1.5,1.75,2];
const STD=[23.976,24,25,29.97,30,48,50,59.94,60,72,90,100,119.88,120,144,165,240];
const hasRVFC='requestVideoFrameCallback' in HTMLVideoElement.prototype;
let files=[],idx=-1,folder='',vfc=0;
let ftCounting=null,fIdx=null,fIdxT=null,ft=null,ftFor=null,fd=0,samples=[],lastMT=null,lastPF=0,cur=null,pos=null,probing=false,scrub=false;
let rate=S.get('rate',1),sort=['name','new','old'].includes(S.get('sort','name'))?S.get('sort','name'):'name',auto=S.get('auto',true),loopAll=S.get('loopAll',false),loopOne=S.get('loopOne',false),shuf=S.get('shuf',false);
let hist=[],seen=new Set();
let stepQ=0,stepping=false;
let tipEl=null;
v.volume=S.get('vol',1);v.muted=S.get('muted',false);

const fmt=t=>{if(!isFinite(t))t=0;t=Math.max(0,t);const h=Math.floor(t/3600),m=Math.floor(t/60)%60,s=Math.floor(t%60);return (h?h+':'+String(m).padStart(2,'0'):m)+':'+String(s).padStart(2,'0')};
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const size=b=>b>=1e9?(b/1e9).toFixed(2)+' GB':(b/1e6).toFixed(b>=1e8?0:1)+' MB';
const when=ms=>new Date(ms).toLocaleString([],{month:'short',day:'numeric',hour:'numeric',minute:'2-digit'});
const icon=id=>`<svg><use href="#i-${id}"/></svg>`;
const median=a=>{const s=[...a].sort((x,y)=>x-y);return s[s.length>>1]};
const snap=d=>{const r=1/d;let best=null,err=1;for(const s of STD){const e=Math.abs(r-s)/s;if(e<err){err=e;best=s}}return err<0.015?1/best:d};

/* ---------- folder & list ---------- */
function openTarget(t){
  const ok=t.files.map(f=>({name:f.name,path:f.path,size:f.size,lastModified:f.mtime}));
  if(!ok.length){osd('No playable videos found there');return}
  files=ok;folder=t.folder;idx=-1;$('#q').value='';hist=[];seen=new Set();sortFiles();
  let i=t.start?files.findIndex(f=>f.path===t.start):0;if(i<0)i=0;
  renderList();load(i);
}
async function openPath(p){try{openTarget(await invoke('open_target',{path:p}))}catch(e){osd(String(e))}}
function sortFiles(){
  const keep=files[idx];
  const c=new Intl.Collator(undefined,{numeric:true,sensitivity:'base'});
  if(sort==='new')files.sort((a,b)=>b.lastModified-a.lastModified);
  else if(sort==='old')files.sort((a,b)=>a.lastModified-b.lastModified);
  else files.sort((a,b)=>c.compare(a.name,b.name));
  if(keep)idx=files.indexOf(keep);
}
/* ---------- up next thumbnails ---------- */
const thKey=f=>f.path+'|'+f.lastModified+'|'+f.size;
const TH=new Map(Object.entries(S.get('thumbs2',{})));
const thGet=f=>TH.get(thKey(f));
const durStr=d=>{d=Math.round(d);const h=Math.floor(d/3600),m=Math.floor(d%3600/60),x=String(d%60).padStart(2,'0');return h?`${h}:${String(m).padStart(2,'0')}:${x}`:`${m}:${x}`};
const thHtml=r=>!r?'':(r.p?`<img src="${esc(T.core.convertFileSrc(r.p))}" alt="" loading="lazy" decoding="async">`:'')+(r.d?`<span class="len">${durStr(r.d)}</span>`:'');
let thSaveT=0;
function thPut(k,r){
  TH.delete(k);TH.set(k,r);while(TH.size>4000)TH.delete(TH.keys().next().value);
  for(const el of list.querySelectorAll('.th'))if(el.dataset.k===k){el.innerHTML=thHtml(r);thObs.unobserve(el)}
  thVis.delete(k);
  clearTimeout(thSaveT);thSaveT=setTimeout(()=>S.set('thumbs2',Object.fromEntries(TH)),1500);
}
const thQ=[],thVis=new Set(),thMax=Math.min(6,Math.max(2,Math.floor((navigator.hardwareConcurrency||4)/2)));let thActive=0;
// rows on screen first, then the most recently scrolled past
const thNext=()=>{let i=thQ.findIndex(k=>thVis.has(k));if(i<0)i=thQ.length-1;return thQ.splice(i,1)[0]};
const thBusy=new Set();let thWait=0;
// with the panel closed: the uncached video nearest the current one, one at a time
function thNear(){
  const c=Math.max(0,idx);
  for(let d=0;d<files.length;d++){
    for(const i of d?[c+d,c-d]:[c]){const f=files[i];if(f){const k=thKey(f);if(!TH.has(k)&&!thBusy.has(k))return k}}
  }
  return null;
}
function thRun(){
  let busy=true;try{busy=clip.busy}catch(e){}
  if(busy){clearTimeout(thWait);thWait=setTimeout(thRun,3000);return}
  const open=$('#app').classList.contains('showside');
  while(thActive<(open?thMax:1)){
    let k=null;
    while(open&&thQ.length&&!k){const q=thNext();if(!TH.has(q)&&!thBusy.has(q))k=q}
    if(!k)k=thNear();
    if(!k)break;
    const f=files.find(x=>thKey(x)===k);if(!f)break;
    thActive++;thBusy.add(k);
    invoke('list_thumb',{path:f.path}).then(r=>thPut(k,{p:r.thumb||null,d:r.dur||null}),()=>thPut(k,{p:null,d:null})).finally(()=>{if(!TH.has(k))TH.set(k,{p:null,d:null});thActive--;thBusy.delete(k);thRun()});
  }
}
const thObs=new IntersectionObserver(es=>{for(const e of es){const k=e.target.dataset.k;if(e.isIntersecting){thVis.add(k);if(!TH.has(k)&&!thQ.includes(k))thQ.push(k)}else thVis.delete(k)}thRun()},{root:list,rootMargin:'150px'});
list.addEventListener('error',e=>{const im=e.target;if(im.tagName!=='IMG')return;const th=im.closest('.th');if(!th)return;const k=th.dataset.k,r=TH.get(k);im.remove();if(r&&r.p){TH.delete(k);if(!thQ.includes(k))thQ.push(k);thRun()}},true);
function thWatch(){thObs.disconnect();thVis.clear();for(const el of list.querySelectorAll('.th'))if(!TH.has(el.dataset.k))thObs.observe(el);thRun()}

/* ---------- autoplay, loop, shuffle ---------- */
const REP='M7 7h10v3l4-4-4-4v3H5v6h2V7zm10 10H7v-3l-4 4 4 4v-3h12v-6h-2v4z',ONE='M13 15V9h-1l-2 1v1h1.5v4H13z';
const SHUF='M10.59 9.17 5.41 4 4 5.41l5.17 5.17 1.42-1.41zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4h-5.5zm.33 9.41-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04-3.13-3.13z';
function setTip(el,t){el.dataset.tip=t;el.setAttribute('aria-label',t);if(tipEl===el)tipRefresh()}
function modeUI(){
  v.loop=!auto&&loopOne;
  const lb=$('#loopB'),sb=$('#shufB'),lon=auto?loopAll:loopOne;
  lb.innerHTML=`<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${REP}${!auto&&loopOne?ONE:''}"/>${auto&&loopAll?'<circle cx="12" cy="12" r="1.8"/>':''}</svg>`;
  lb.setAttribute('aria-pressed',lon);setTip(lb,lon?'Stop looping':auto?'Loop all videos':'Loop this video');
  sb.hidden=!auto;
  sb.innerHTML=`<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${SHUF}"/>${shuf?'<circle cx="5.2" cy="12.2" r="1.7"/>':''}</svg>`;
  sb.setAttribute('aria-pressed',shuf);setTip(sb,shuf?'Stop shuffling':'Shuffle');
  $('#auto').checked=auto;$('#autoL').dataset.tip=auto?'Autoplay is on':'Autoplay is off';if(tipEl===$('#autoL'))tipRefresh();
}
function setModes(o){
  if('auto' in o){auto=o.auto;S.set('auto',auto)}
  if('loopAll' in o){loopAll=o.loopAll;S.set('loopAll',loopAll)}
  if('loopOne' in o){loopOne=o.loopOne;S.set('loopOne',loopOne)}
  if('shuf' in o){shuf=o.shuf;S.set('shuf',shuf);seen=new Set(files[idx]?[files[idx].path]:[])}
  modeUI();btnState();
}
const shuffling=()=>auto&&shuf;
function nextIdx(manual){
  if(idx<0||!files.length)return -1;
  if(shuffling()){
    let pool=files.map((f,i)=>i).filter(i=>i!==idx&&!seen.has(files[i].path));
    if(!pool.length){if(!manual&&!loopAll)return -1;seen=new Set([files[idx].path]);pool=files.map((f,i)=>i).filter(i=>i!==idx);if(!pool.length)return loopAll?idx:-1}
    return pool[Math.floor(Math.random()*pool.length)];
  }
  if(idx<files.length-1)return idx+1;
  return auto&&loopAll?0:-1;
}
function prevIdx(){
  if(shuffling()&&hist.length>1){const p=hist[hist.length-2];const j=files.findIndex(f=>f.path===p);if(j>=0)return j}
  return idx>0?idx-1:-1;
}

function countLine(q,n){
  const where=files.length?dirOf(files[0].path):'';
  $('#count').innerHTML=!files.length?'No folder open':q?`${n} of ${files.length}`:idx>=0?`<span class="cpath">${esc(where)}</span><span class="cpos">&nbsp;· ${idx+1} / ${files.length}</span>`:`${files.length} video${files.length>1?'s':''}`;
  $('#count').title=where;
}
let listFor=null;
// switching videos only moves the highlight; the list is rebuilt when the folder, search or sort changes
function markCur(){
  if(listFor!==files||list.querySelector('.none'))return renderList();
  const q=$('#q').value.trim().toLowerCase();
  for(const li of list.querySelectorAll('.it.cur')){li.classList.remove('cur');li.querySelector('.n').textContent=+li.dataset.i+1}
  const li=list.querySelector(`.it[data-i="${idx}"]`);
  if(li){li.classList.add('cur');li.querySelector('.n').innerHTML=icon('play');if(li.offsetParent)li.scrollIntoView({block:'nearest'})}
  countLine(q,list.querySelectorAll('.it').length);
}
function renderList(){
  const q=$('#q').value.trim().toLowerCase();
  const shown=files.map((f,i)=>[f,i]).filter(([f])=>!q||f.name.toLowerCase().includes(q));
  $('#fname').textContent=files.length?folder:'Up next';
  countLine(q,shown.length);
  $('#q').placeholder=files.length?`Search ${files.length} video${files.length>1?'s':''}`:'Search videos';
  list.innerHTML=!files.length?'<li class="none">No videos</li>':!shown.length?'<li class="none">No matches</li>':shown.map(([f,i])=>`<li class="it${i===idx?' cur':''}" data-i="${i}" tabindex="0"><span class="n">${i===idx?icon('play'):i+1}</span><span class="th" data-k="${esc(thKey(f))}">${thHtml(thGet(f))}</span><span class="tx"><span class="nm">${esc(f.name)}</span><span class="sub">${esc(when(f.lastModified))} · ${size(f.size)}</span></span></li>`).join('');
  listFor=files;thWatch();
  const c=list.querySelector('.cur');if(c&&c.offsetParent)c.scrollIntoView({block:'nearest'});
}
function load(i,play=true){
  if(i<0||i>=files.length)return;
  const back=hist.length>1&&files[i]&&hist[hist.length-2]===files[i].path;
  idx=i;const f=files[i];
  if(back)hist.pop();else if(hist[hist.length-1]!==f.path)hist.push(f.path);if(hist.length>200)hist.shift();
  seen.add(f.path);
  fd=0;samples=[];lastMT=null;cur=null;pos=null;ft=null;ftFor=null;fIdx=null;
  P.classList.remove('empty');$('#err').hidden=true;
  v.defaultPlaybackRate=rate;v.src=T.core.convertFileSrc(f.path);v.playbackRate=rate;
  if(play)v.play().catch(()=>{});
  $('#title').textContent=f.name;document.title=f.name+' - RadClip';win.setTitle(f.name+' - RadClip').catch(()=>{});
  markCur();btnState();ui();
  probe=null;probeFor=null;if(!infop.hidden){renderInfo();loadProbe().then(renderInfo)}
  loadFrameTimes();
  clipFileChanged();
}
/* ---------- video info panel ---------- */
const infop=$('#infop'),ib=$('#ib');
let probe=null,probeFor=null;
// whole rates as is, the common NTSC rates to two places (29.97), halves to one (12.5), anything else rounded (35.218 → 35)
const fpsStr=r=>{const n=Math.round(r);if(Math.abs(r-n)<0.01)return String(n);
  if(Math.abs(r*1.001-Math.round(r*1.001))<0.01&&[24,30,48,60,120].includes(Math.round(r*1.001)))return r.toFixed(2);
  if(Math.abs(r*2-Math.round(r*2))<0.01)return r.toFixed(1);return String(n)};
const chans=n=>!n?null:n===1?'Mono':n===2?'Stereo':n===6?'5.1':n===8?'7.1':n+' channels';
const dirOf=p=>p.replace(/[\\/][^\\/]*$/,'');
async function loadProbe(){
  const f=files[idx];if(!f||probeFor===f.path)return;
  probeFor=f.path;probe=null;
  try{const d=await invoke('probe_file',{path:f.path});if(probeFor===f.path)probe=d}
  catch(e){if(probeFor===f.path)probe={error:String(e),tracks:[]}}
}
function renderInfo(){
  if(infop.hidden)return;
  const f=files[idx];
  if(!f){ib.innerHTML='<div class="ifile">No video open</div>';return}
  const p=probe,tr=(p&&p.tracks)||[],vt=tr.find(t=>t.kind==='Video'),at=tr.filter(t=>t.kind==='Audio');
  const dur=isFinite(v.duration)?v.duration:(p&&p.duration);
  const fps=(vt&&vt.fps)||(fd?1/fd:0),h=(vt&&vt.height)||v.videoHeight;
  const codec=vt?vt.codec.replace(' (AVC)','').replace('H.265 (HEVC)','HEVC'):'–';
  const cont=p&&p.container?p.container.replace(/^Matroska \(MKV\)$/,'MKV').replace(/^QuickTime \(MOV\)$/,'MOV'):(f.name.split('.').pop()||'').toUpperCase();
  const tile=(big,small)=>`<div class="tile"><b>${esc(big)}</b><small>${esc(small)}</small></div>`;
  let out='<div class="tiles">'+
    tile(h?h+'p'+(fps?Math.round(ft&&vfr()?(ft.length-1)/ft[ft.length-1]:fps):''):'–',ft&&vfr()?'Resolution · variable fps':'Resolution')+tile(codec,'Video codec')+tile(dur&&f.size?(f.size*8/dur/1e6).toFixed(1):'–','Mbps')+
    tile(dur?fmt(dur):'–','Length')+tile(size(f.size),'Size')+tile(cont||'–','Container')+'</div>';
  if(at.length)out+='<div><div class="ilab">Audio tracks</div>'+at.map((t,i)=>`<div class="itrk"><span class="n">${i+1}</span><span class="t">${esc(t.name||'Track '+(i+1))}</span><span class="d">${esc([t.codec,t.sample_rate?+(t.sample_rate/1000).toFixed(1)+' kHz':null,chans(t.channels)].filter(Boolean).join(' · '))}</span></div>`).join('')+'</div>';
  const app=p&&p.app?(/obs/i.test(p.app)?'OBS':p.app):null;
  out+=`<div class="ifile">${esc(f.path)}<br>Modified ${esc(new Date(f.lastModified).toLocaleString([],{month:'short',day:'numeric',year:'numeric',hour:'numeric',minute:'2-digit'}))}${app?' · muxed by '+esc(app):''}${!p?' · reading…':p.error?' · couldn\'t read details':''}</div>`;
  out+='<div class="ilive"><span id="ipos"></span></div>';
  ib.innerHTML=out;
  liveInfo();
}
/* Real frame start times, read from the file when the info panel opens, so the frame
   counter is exact even when frames aren't evenly spaced. */
async function loadFrameTimes(){
  const f=files[idx];if(!f||!f.path||ftFor===f.path)return;
  ftFor=f.path;ftCounting=f.path;liveInfo(null,true);
  try{const r=await invoke('frame_times',{path:f.path});if(files[idx]===f&&r.length>1){ft=r;if(clip.on)clipRender()}}catch(e){}
  if(ftCounting===f.path){ftCounting=null;liveInfo(null,true)}
}
// nearest frame start, so small timestamp rounding or offset differences between the file and the player don't land on the frame before
function frameAt(t){let lo=0,hi=ft.length-1;while(lo<hi){const m=(lo+hi+1)>>1;if(ft[m]<=t)lo=m;else hi=m-1}
  if(lo+1<ft.length&&ft[lo+1]-t<(ft[lo+1]-ft[lo])/2)lo++;return lo}
const vfr=()=>{if(!ft||ft.length<10)return false;const g=[];for(let i=1;i<ft.length;i++)g.push(ft[i]-ft[i-1]);const m=[...g].sort((a,b)=>a-b)[g.length>>1];return g.filter(x=>Math.abs(x-m)>m*0.25).length>g.length*0.02};
// frame number from a time: real timestamps once loaded, else time ÷ frame length
function idxFromTime(t){
  if(ft)return frameAt(t);
  const p=probe,vt=p&&(p.tracks||[]).find(x=>x.kind==='Video'),f=fd||((vt&&vt.fps)?1/vt.fps:0);
  return f?Math.round(t/f):null;
}
function liveInfo(t,force){
  if(infop.hidden||!$('#ipos'))return;
  if(stepping&&!force)return;
  if(t==null)t=v.paused&&cur!=null&&pos==null?cur:v.currentTime;
  // after a frame step the counter follows the step itself, so each new frame is exactly ±1
  const i=(fIdx!=null&&Math.abs(t-fIdxT)<1e-4)?fIdx:idxFromTime(t);
  const el=$('#ipos');
  // only an exact count from the file's own frame list is shown
  if(ft){const n=ft.length;el.dataset.s='';el.textContent=`Frame ${(Math.min(Math.max(i,0),n-1)+1).toLocaleString()} of ${n.toLocaleString()}`;return}
  // set once, so the dots keep animating instead of restarting on every playback tick
  if(ftCounting){if(el.dataset.s!=='count'){el.dataset.s='count';el.innerHTML='Counting frames<span class="dots" aria-hidden="true"><i>.</i><i>.</i><i>.</i></span>'}return}
  el.dataset.s='';
  el.textContent=ftFor===(files[idx]&&files[idx].path)?"Couldn't count frames":'';
}
async function showInfo(on){
  if(typeof on!=='boolean')on=infop.hidden;
  if(on){if(clip.busy)return;closeOthers('info')}
  infop.hidden=!on;$('#inf').classList.toggle('on',on);
  if(on){renderInfo();await Promise.all([loadProbe(),loadFrameTimes()]);if(!infop.hidden)renderInfo()}
}

/* ---------- frame tracking ---------- */
function onFrame(now,md){
  const mt=md.mediaTime;
  if(lastMT!=null&&!v.seeking&&!v.paused){
    const d=mt-lastMT,n=md.presentedFrames-lastPF;
    if(d>0.001&&d<0.25&&(isNaN(n)||n===1)){
      samples.push(d);if(samples.length>90)samples.shift();
      if(samples.length>=6)fd=snap(median(samples));
    }
  }
  lastMT=mt;lastPF=md.presentedFrames;cur=mt;
  if(!v.seeking)pos=null;
  ui();
  vfc=v.requestVideoFrameCallback(onFrame);
}
function arm(){if(!hasRVFC)return;if(vfc)v.cancelVideoFrameCallback(vfc);vfc=v.requestVideoFrameCallback(onFrame)}
async function ensureFd(){
  if(fd)return fd;
  if(!hasRVFC){fd=1/30;return fd}
  const c0=cur!=null?cur:v.currentTime,wasMuted=v.muted;
  probing=true;v.muted=true;
  await v.play().catch(()=>{});
  await new Promise(r=>{const t0=performance.now();const chk=()=>(samples.length>=6||performance.now()-t0>1500)?r():setTimeout(chk,25);chk()});
  v.pause();v.muted=wasMuted;
  if(!fd)fd=1/30;
  cur=c0;pos=null;v.currentTime=c0+0.001;
  setTimeout(()=>probing=false,0);
  return fd;
}
/* Frame stepping by real frames, so it also works when frames aren't evenly spaced (variable frame rate).
   Back: seek to just before the current frame's start, which always shows the previous frame.
   Forward: seek ahead one typical frame; if the same frame is still showing, creep forward until a new one appears.
   Presses queue up and each waits for its frame to be shown, so fast clicks never land on the same frame. */

function step(n){
  if(idx<0||!isFinite(v.duration))return;
  if(!v.paused)v.pause();
  stepQ=Math.max(-3,Math.min(3,stepQ+n));
  if(!stepping)runSteps();
}
/* Holding the key or button: one step right away, then keep stepping (each waiting for its frame)
   until released. Repeats aren't queued, so it stops the moment you let go.
   Forward: after the first step, play slowly (about 12 frames a second, muted). Playing decodes frames in
   order, so the pace is steady; stepping would re-decode from the last keyframe every frame, getting slower
   the further from it. Back can't play in reverse, so it steps at a steady pace set by the slowest recent step. */
let held=0,repeat=0,holdT=0,hp=null,hpT=0;
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
function holdStart(dir){
  if(held===dir)return;
  held=dir;step(dir);clearTimeout(holdT);
  holdT=setTimeout(()=>{if(held!==dir)return;if(dir>0&&hasRVFC)holdPlay();else{repeat=dir;if(!stepping)runSteps()}},300);
}
function holdEnd(){held=0;repeat=0;clearTimeout(holdT);stopHoldPlay()}
async function holdPlay(){
  while(stepping)await sleep(10);
  if(held!==1||hp)return;
  await ensureFd();
  if(held!==1)return;
  const hi=clip.on?clip.e:v.duration,end=()=>(cur!=null?cur:v.currentTime)>=hi-(fd||0.02)*1.5;
  if(end())return;
  hp={muted:v.muted,rate:v.playbackRate};probing=true;fIdx=null;
  v.muted=true;v.playbackRate=Math.min(1,Math.max(0.0625,12*(fd||1/30)));
  v.play().catch(()=>{});
  hpT=setInterval(()=>{if(end())stopHoldPlay()},15);
}
function stopHoldPlay(){
  if(!hp)return;
  clearInterval(hpT);v.pause();v.muted=hp.muted;v.playbackRate=hp.rate;hp=null;pos=null;
  setTimeout(()=>{probing=false;ui()},0);
}
addEventListener('blur',holdEnd);
async function runSteps(){
  stepping=true;
  try{
    loadFrameTimes();
    await ensureFd();
    const durs=[];
    while(stepQ!==0||repeat){
      const dir=stepQ?Math.sign(stepQ):repeat;if(stepQ)stepQ-=dir;
      const st=performance.now(),ok=await stepOne(dir),el=performance.now()-st;
      if(!ok){stepQ=0;repeat=0;break}
      durs.push(el);if(durs.length>6)durs.shift();
      // held back: keep an even pace instead of speeding up and slowing down with keyframe distance
      if(repeat&&!stepQ){const w=Math.max(83,...durs)-el;if(w>0)await sleep(w)}
    }
  }finally{stepping=false;pos=null;ui()}
}
function seekFrame(t){
  return new Promise(res=>{
    // done only once the seek has finished AND the new frame is painted (either can come first)
    let done=false,seeked=false,mt=null;
    const finish=x=>{if(done)return;done=true;res(x)};
    if(hasRVFC)v.requestVideoFrameCallback((now,md)=>{mt=md.mediaTime;if(seeked)finish(mt)});
    v.addEventListener('seeked',()=>{seeked=true;if(mt!=null||!hasRVFC)finish(mt!=null?mt:v.currentTime);else setTimeout(()=>finish(cur!=null?cur:v.currentTime),60)},{once:true});
    pos=t;v.currentTime=t;ui();
  });
}
function noteStep(t0,mt,dir){
  const base=(fIdx!=null&&Math.abs(t0-fIdxT)<1e-4)?fIdx:idxFromTime(t0);
  if(base==null){fIdx=null;return}
  fIdx=Math.max(0,base+dir);fIdxT=mt;
}
// exact time to seek to for the neighbouring frame, from the file's frame list (null if not loaded)
function ftTarget(t0,dir){
  if(!ft)return null;
  const i=frameAt(t0),off=t0-ft[i],j=i+dir;
  if(j<0||j>=ft.length)return null;
  const g=(j+1<ft.length?ft[j+1]:ft[j]+(fd||1/30))-ft[j];
  if(Math.abs(off)>g/2)return null;
  return ft[j]+off+Math.min(0.001,g/4);
}
async function stepOne(dir){
  const d=fd||1/30,lo=clip.on?clip.s:0,hi=clip.on?clip.e:v.duration;
  const t0=cur!=null?cur:v.currentTime;
  const moved=mt=>dir>0?mt>t0+0.0001:mt<t0-0.0001;
  const done=mt=>{noteStep(t0,mt,dir);liveInfo(mt,true);return true};
  if(dir<0&&t0<=lo+0.0005)return false;
  const tg=ftTarget(t0,dir);
  if(tg!=null&&(dir<0||tg<hi)){const mt=await seekFrame(Math.max(lo,tg));if(moved(mt))return done(mt)}
  if(dir<0){
    // just before this frame's start; if that still shows this frame (timestamp rounding), reach further back
    for(const back of [0.0005,d*0.25,d*0.5,d,d*2]){
      const mt=await seekFrame(Math.max(lo,t0-back));
      if(moved(mt))return done(mt);
      if(t0-back<=lo)break;
    }
    return false;
  }
  let t=t0+d+0.001;
  for(let k=0;k<10;k++){
    if(t>=hi){if(hi<v.duration)await seekFrame(hi);return false}
    const mt=await seekFrame(t);
    if(moved(mt))return done(mt);
    t+=d*0.5;
  }
  return false;
}

/* ---------- transport ---------- */
function toggle(){if(idx<0)return;if(v.paused){pos=null;if(clip.on&&(cur!=null?cur:v.currentTime)>=clip.e-(fd||0.02))v.currentTime=clip.s;v.play().catch(()=>{})}else v.pause()}
const clampT=t=>clip.on&&!clip.drag?Math.min(Math.max(t,clip.s),clip.e):t;
function seekTo(t){if(idx<0||!isFinite(v.duration))return;pos=null;v.currentTime=clampT(Math.max(0,Math.min(t,v.duration)))}
/* while dragging: the bar follows the pointer, and only the newest position is fetched (no queue of seeks) */
let scrubT=null,seekNext=null,scrubDone=false;
function scrubSeek(t){
  if(idx<0||!isFinite(v.duration))return;
  t=clampT(Math.max(0,Math.min(t,v.duration)));scrubT=t;pos=null;ui();
  if(v.seeking){seekNext=t;return}
  v.currentTime=t;
}
function scrubEnd(){if(v.seeking||seekNext!=null)scrubDone=true;else scrubT=null;ui()}
function seekBy(s){seekTo(v.currentTime+s);osd((s>0?'+':'−')+Math.abs(s)+' s')}
function go(d){const j=d>0?nextIdx(true):prevIdx();if(j>=0&&j<files.length)load(j)}
function ui(){
  const d=v.duration;
  const t=scrubT!=null?scrubT:(v.seeking&&pos!=null)?pos:(v.paused&&cur!=null&&!v.seeking)?cur:v.currentTime;
  const p=d?Math.min(1,t/d):0;
  played.style.width=p*100+'%';knob.style.left=p*100+'%';
  timeEl.textContent=fmt(t)+' / '+fmt(d);
  liveInfo(t);
  clipTick(t);
}
function btnState(){
  $('#play').innerHTML=icon(v.paused?'play':'pause');$('#play').dataset.tip=v.paused?'Play':'Pause';$('#play').setAttribute('aria-label',$('#play').dataset.tip);tipRefresh();
  $('#prev').disabled=prevIdx()<0;$('#next').disabled=idx<0||(!shuffling()&&idx>=files.length-1&&!(auto&&loopAll))||(shuffling()&&files.length<2&&!loopAll);
}
function volUI(){const m=v.muted||v.volume===0;$('#mute').innerHTML=icon(m?'voff':'von');$('#mute').dataset.tip=m?'Unmute':'Mute';$('#mute').setAttribute('aria-label',$('#mute').dataset.tip);tipRefresh();vol.value=m?0:v.volume;vol.style.setProperty('--v',(m?0:v.volume)*100+'%')}
function menuUI(){menu.innerHTML='<div class="mh">Playback speed</div>'+RATES.map(r=>`<button data-r="${r}" class="${r===rate?'on':''}">${r===1?'Normal':r+'×'}</button>`).join('');$('#spd').textContent=rate+'×'}
function setRate(r){rate=r;v.playbackRate=r;v.defaultPlaybackRate=r;S.set('rate',r);menuUI();osd(r+'×')}
function bumpRate(d){const i=RATES.indexOf(rate);const j=Math.max(0,Math.min(RATES.length-1,(i<0?3:i)+d));setRate(RATES[j])}
let fsOn=false;
async function fullscreen(on){
  if(typeof on!=='boolean')on=!fsOn;
  try{await win.setFullscreen(on);fsOn=on}catch(e){}
  fsUI();
}
function fsUI(){const on=fsOn;$('#fs').innerHTML=icon(on?'fsx':'fs');$('#fs').dataset.tip=on?'Exit full screen':'Full screen';$('#fs').setAttribute('aria-label',$('#fs').dataset.tip);tipRefresh()}
let osdT,idleT;
function osd(t){const o=$('#osd');o.textContent=t;o.classList.add('on');clearTimeout(osdT);osdT=setTimeout(()=>o.classList.remove('on'),700)}
function flash(id){const f=$('#flash');f.innerHTML=icon(id);f.classList.remove('go');void f.offsetWidth;f.classList.add('go')}
function idleKick(){P.classList.remove('idle');clearTimeout(idleT);idleT=setTimeout(()=>{if(!v.paused&&!scrub&&!menu.classList.contains('on')&&!clip.on&&infop.hidden){P.classList.add('idle');tipHide()}},2500)}

/* ---------- video events ---------- */
v.addEventListener('loadeddata',arm);
v.addEventListener('loadedmetadata',()=>{ui();renderInfo();th=null;thumb.classList.remove('ready');loadThumbs()});
v.addEventListener('timeupdate',()=>{if(!hasRVFC||v.paused)ui()});
v.addEventListener('seeked',()=>{if(seekNext!=null){const t=seekNext;seekNext=null;v.currentTime=t;return}if(scrubDone){scrubDone=false;scrubT=null}if(!hasRVFC){cur=v.currentTime;pos=null}ui()});
v.addEventListener('play',()=>{if(probing)return;btnState();flash('play');idleKick()});
v.addEventListener('pause',()=>{if(probing)return;btnState();flash('pause');P.classList.remove('idle')});
v.addEventListener('volumechange',()=>{if(probing)return;volUI();S.set('vol',v.volume);S.set('muted',v.muted)});
v.addEventListener('ended',()=>{const j=auto?nextIdx(false):-1;if(j>=0)load(j);else btnState()});
v.addEventListener('error',()=>{if(v.getAttribute('src'))$('#err').hidden=false});

/* ---------- controls ---------- */
$('#play').onclick=toggle;
$('#prev').onclick=()=>go(-1);$('#next').onclick=()=>go(1);
for(const [id,dir] of [['#fb',-1],['#ff',1]]){
  const b=$(id);
  b.addEventListener('pointerdown',e=>{if(e.button===0){b.setPointerCapture(e.pointerId);holdStart(dir)}});
  for(const ev of ['pointerup','pointercancel','lostpointercapture'])b.addEventListener(ev,holdEnd);
  b.onclick=e=>{if(e.detail===0)step(dir)};  // Enter/Space on the focused button
}
$('#mute').onclick=()=>{v.muted=!v.muted;if(!v.muted&&v.volume===0)v.volume=.5};
vol.oninput=()=>{v.volume=+vol.value;v.muted=+vol.value===0;vol.style.setProperty('--v',vol.value*100+'%')};
$('#fs').onclick=()=>fullscreen();
$('#inf').onclick=()=>showInfo();
$('#infx').onclick=()=>showInfo(false);
/* only one of: info panel, clip box, speed menu, up next list */
function closeOthers(keep){
  if(keep!=='info'&&!infop.hidden)showInfo(false);
  if(keep!=='clip'&&clip.on)clipOpen(false);
  if(keep!=='speed')menu.classList.remove('on');
  if(keep!=='side')$('#app').classList.remove('showside');
}
const side=on=>{if(typeof on!=='boolean')on=!$('#app').classList.contains('showside');if(on){if(clip.busy)return;closeOthers('side')}$('#app').classList.toggle('showside',on);$('#lst').classList.toggle('on',on);if(on)requestAnimationFrame(thWatch)};
$('#lst').onclick=e=>{e.stopPropagation();side()};
$('#sclose').onclick=()=>side(false);
$('#spd').onclick=e=>{e.stopPropagation();const on=!menu.classList.contains('on');if(on){if(clip.busy)return;closeOthers('speed')}menu.classList.toggle('on',on)};
menu.onclick=e=>{const b=e.target.closest('[data-r]');if(b){setRate(+b.dataset.r);menu.classList.remove('on')}};
document.addEventListener('click',e=>{if(!e.target.closest('#menu,#spd'))menu.classList.remove('on')});
document.addEventListener('fullscreenchange',fsUI);
P.addEventListener('click',e=>{if(!e.target.isConnected||e.target.closest('.controls,.menu,.clipbox,.empty-state,.err,.infop,.wbar'))return;if(menu.classList.contains('on')){menu.classList.remove('on');return}if($('#app').classList.contains('showside')){side(false);return}toggle()});
P.addEventListener('dblclick',e=>{if(e.target.closest('.controls,.empty-state,.infop,.wbar'))return;fullscreen()});
P.addEventListener('pointermove',idleKick);
P.addEventListener('pointerleave',()=>{if(!v.paused&&!scrub)P.classList.add('idle')});

const frac=e=>{const r=prog.getBoundingClientRect();return Math.min(1,Math.max(0,(e.clientX-r.left)/r.width))};
prog.addEventListener('pointermove',e=>{
  const r=prog.getBoundingClientRect(),f=frac(e);
  hov.style.width=f*100+'%';
  tip.style.left=Math.min(Math.max(f*r.width,32),r.width-32)+'px';
  tip.textContent=fmt(f*(v.duration||0));
  thumbAt(f,r.width);
  if(clip.drag){clipDragTo(f*v.duration);return}
  if(scrub)scrubSeek(f*v.duration);
});
prog.addEventListener('pointerdown',e=>{if(idx<0)return;if(clipGrab(e))return;scrub=true;prog.classList.add('drag');prog.setPointerCapture(e.pointerId);scrubSeek(frac(e)*v.duration)});
const endScrub=()=>{if(!scrub)return;scrub=false;clip.drag=null;prog.classList.remove('drag');scrubEnd()};
prog.addEventListener('pointerup',endScrub);prog.addEventListener('pointercancel',endScrub);
prog.addEventListener('pointerleave',()=>{if(!scrub)hov.style.width='0'});

list.addEventListener('click',e=>{const li=e.target.closest('[data-i]');if(li)load(+li.dataset.i)});
list.addEventListener('keydown',e=>{const li=e.target.closest('[data-i]');if(li&&e.key==='Enter'){e.stopPropagation();load(+li.dataset.i)}});
const SORTS=[['name','Name'],['new','Newest first'],['old','Oldest first']];
const smenu=$('#smenu');
function sortUI(){const lbl=SORTS.find(x=>x[0]===sort)[1];setTip($('#sortBtn'),'Sort: '+lbl);$('#sdot').hidden=sort==='name';smenu.innerHTML=SORTS.map(([k,l])=>`<button data-s="${k}" class="${k===sort?'on':''}">${l}</button>`).join('')}
$('#sortBtn').onclick=e=>{e.stopPropagation();smenu.classList.toggle('on')};
smenu.onclick=e=>{const b=e.target.closest('[data-s]');if(!b)return;sort=b.dataset.s;S.set('sort',sort);smenu.classList.remove('on');sortFiles();renderList();btnState();sortUI()};
document.addEventListener('click',e=>{if(!e.target.closest('.sortw'))smenu.classList.remove('on')});
if(!SORTS.some(x=>x[0]===sort))sort='name';
sortUI();
$('#q').addEventListener('input',renderList);
$('#q').addEventListener('keydown',e=>{if(e.key==='Escape'){e.stopPropagation();e.preventDefault();if(e.target.value){e.target.value='';renderList()}else{srchShow(false);$('#srchB').focus()}}else if(e.key==='Enter'){const li=list.querySelector('[data-i]');if(li)load(+li.dataset.i)}});
$('#auto').onchange=e=>setModes({auto:e.target.checked});
$('#loopB').onclick=()=>auto?setModes({loopAll:!loopAll}):setModes({loopOne:!loopOne});
$('#shufB').onclick=()=>setModes({shuf:!shuf});
function srchShow(on){$('#srch').hidden=!on;$('#srchB').setAttribute('aria-expanded',on);if(on)$('#q').focus();else if($('#q').value){$('#q').value='';renderList()}}
$('#srchB').onclick=()=>srchShow($('#srch').hidden);

/* ---------- opening files ---------- */
const VEXT=['mp4','m4v','mkv','webm','mov','ogv'];
const pickDir=async()=>{try{const r=await invoke('plugin:dialog|open',{options:{directory:true,multiple:false,title:'Open a folder of videos'}});if(r)openPath(r)}catch(e){osd(String(e))}};
$('#pick1').onclick=pickDir;$('#pick2').onclick=pickDir;
$('#pickF').onclick=async()=>{try{const r=await invoke('plugin:dialog|open',{options:{directory:false,multiple:false,title:'Open a video',filters:[{name:'Videos',extensions:VEXT}]}});if(r)openPath(r)}catch(e){osd(String(e))}};
T.event.listen('tauri://drag-enter',()=>document.body.classList.add('drop'));
T.event.listen('tauri://drag-leave',()=>document.body.classList.remove('drop'));
T.event.listen('tauri://drag-drop',e=>{document.body.classList.remove('drop');const p=e.payload&&e.payload.paths;if(p&&p.length)openPath(p[0])});
T.event.listen('open-path',e=>openPath(e.payload));
invoke('initial_path').then(p=>{if(p)openPath(p)});

/* ---------- window buttons (the app draws its own title area) ---------- */
$('#wmin').onclick=()=>win.minimize().catch(()=>{});
$('#wmax').onclick=()=>win.toggleMaximize().catch(()=>{});
$('#wclose').onclick=()=>win.close().catch(()=>{});
async function maxUI(){
  try{
    const m=await win.isMaximized();
    $('#wmax').innerHTML=m?'<svg viewBox="0 0 11 11" aria-hidden="true"><rect x="1" y="3" width="7" height="7" rx="1.2"/><path d="M3 3V2.2C3 1.5 3.5 1 4.2 1H8.8C9.5 1 10 1.5 10 2.2V6.8C10 7.5 9.5 8 8.8 8H8"/></svg>':'<svg viewBox="0 0 11 11" aria-hidden="true"><rect x="1" y="1" width="9" height="9" rx="1.5"/></svg>';
    $('#wmax').setAttribute('aria-label',m?'Restore':'Maximize');
  }catch(e){}
}
let maxT;addEventListener('resize',()=>{clearTimeout(maxT);maxT=setTimeout(maxUI,120)});maxUI();

/* ---------- timeline previews ---------- */
const thumb=$('#thumb');let th=null;
function thumbAt(f,W){
  if(!th||!files[idx]||th.file!==files[idx].path){thumb.classList.remove('ready');return}
  const i=Math.min(th.count-1,Math.floor(f*(v.duration||0)/th.interval));
  thumb.style.backgroundPosition=`${-(i%th.cols)*th.w}px ${-Math.floor(i/th.cols)*th.h}px`;
  thumb.style.left=Math.min(Math.max(f*W,th.w/2),W-th.w/2)+'px';
}
function loadThumbs(){
  const f=files[idx];if(!f||!v.videoWidth||!isFinite(v.duration))return;
  const path=f.path;
  setTimeout(()=>{
    if(!files[idx]||files[idx].path!==path)return;
    invoke('thumbs',{path,duration:v.duration,w:v.videoWidth,h:v.videoHeight}).then(t=>{
      if(!files[idx]||files[idx].path!==path)return;
      th={...t,file:path};
      thumb.style.width=t.w+'px';thumb.style.height=t.h+'px';
      thumb.style.backgroundImage=`url("${T.core.convertFileSrc(t.sheet)}")`;
      thumb.style.backgroundSize=`${t.cols*t.w}px ${t.rows*t.h}px`;
      thumb.classList.add('ready');
    }).catch(()=>{});
  },400);
}

/* ---------- tooltips ---------- */
const ytip=$('#ytip');
function tipShow(b){
  tipEl=b;$('#ytt').textContent=b.dataset.tip;ytip.classList.toggle('wrap',b.dataset.tip.length>40);$('#ytk').textContent=b.dataset.key||'';
  const r=b.getBoundingClientRect(),w=ytip.offsetWidth,h=ytip.offsetHeight;
  const x=Math.max(8,Math.min(innerWidth-w-8,r.left+r.width/2-w/2));
  let y=r.top-h-10;if(y<44)y=r.bottom+10;
  ytip.style.transform=`translate(${x}px,${y}px)`;ytip.classList.add('on');
}
function tipHide(){tipEl=null;ytip.classList.remove('on')}
function tipRefresh(){if(tipEl)tipShow(tipEl)}
P.addEventListener('pointerover',e=>{const b=e.target.closest('[data-tip]');if(b&&!b.disabled)tipShow(b);else tipHide()});
P.addEventListener('pointerleave',tipHide);
document.body.appendChild(ytip);
const sideEl=$('.side');
sideEl.addEventListener('pointerover',e=>{const b=e.target.closest('[data-tip]');if(b&&!b.disabled)tipShow(b);else tipHide()});
sideEl.addEventListener('pointerleave',tipHide);
sideEl.addEventListener('pointerdown',tipHide);
modeUI();btnState();
P.addEventListener('pointerdown',e=>{if(!e.target.closest('[data-tip]'))tipHide()});

/* ---------- clip ---------- */
const clip={on:false,s:0,e:0,drag:null,busy:false,file:null,aSel:null,enc:null,last:null,saved:null,done:false,err:null,meta:null};
const cbox=$('#clipbox');
const RES=[2160,1440,1080,720,480,360,240];
// GIF stores frame delays in hundredths of a second, so only 100/n rates play evenly; Auto uses 20 and 10
const GIFR=[50,25,20,15,10];
const fpsKey=()=>curFmt()==='gif'?'qFpsGif':'qFps';
const gifRates=sf=>{const l=GIFR.filter(x=>x<=sf+0.5);return l.length?l:[Math.round(sf)]};
const fmt3=t=>{t=Math.max(0,t||0);const m=Math.floor(t/60),s=Math.floor((t-m*60)*10)/10;return m+':'+s.toFixed(1).padStart(4,'0')};
const audTracks=()=>((probe&&probe.tracks)||[]).filter(t=>t.kind==='Audio');
function clipSrc(){
  const vt=((probe&&probe.tracks)||[]).find(t=>t.kind==='Video');
  return {h:v.videoHeight||(vt&&vt.height)||1080,w:v.videoWidth||(vt&&vt.width)||1920,fps:srcRate((vt&&vt.fps)||(fd?1/fd:60)),codec:(vt&&vt.codec)||''};
}
/* The rate a recording runs at. With a variable frame rate the reported rate is an average (a 60 fps
   game recording that drops frames can report 38.986), so the rate comes from the frame timings instead:
   the average of the single-frame gaps (those within 1.5x of the shortest, leaving out dropped frames and
   idle stretches; averaging evens out timestamps rounded to the millisecond), then the nearest standard
   rate. Picking that rate keeps the recording's own frame timing, since export only resamples when the
   rate changes. */
const STD_FPS=[240,165,144,120,100,90,75,60,50,48,30,25,24,20,15,12,10];
function srcRate(avg){
  if(!ft||ft.length<40||!vfr())return avg;
  const g=[];for(let i=1;i<ft.length;i++)if(ft[i]>ft[i-1])g.push(ft[i]-ft[i-1]);
  g.sort((a,b)=>a-b);const lo=g[Math.floor(g.length*0.05)],one=g.filter(x=>x<=lo*1.5);
  const gap=one.reduce((a,b)=>a+b,0)/one.length;
  if(!(gap>0))return avg;
  const r=Math.max(avg,1/gap),s=STD_FPS.find(x=>Math.abs(x-r)/x<0.03);
  return s||Math.round(r);
}/* Format is always shown; Quality (resolution, frame rate, audio) is Auto unless you change one of them.
   Each setting is Auto on its own, so Auto ones keep adapting to the format and size. */
const FMTN={h264:'H.264',hevc:'HEVC',av1:'AV1',gif:'GIF'};
const curFmt=()=>S.get('clipFormat','av1');
const qRes=()=>String(S.get('qRes','auto')),qFps=()=>String(S.get(fpsKey(),'auto'));
const clipAud=()=>curFmt()==='gif'?[]:(clip.aSel||defaultAudio());
const audCustom=()=>curFmt()!=='gif'&&!!clip.aSel&&clip.aSel.join()!==defaultAudio().join();
const isCustom=()=>qRes()!=='auto'||qFps()!=='auto'||audCustom();
function defaultAudio(){
  const a=audTracks(),n=a.length;
  if(n<=1)return a.map((_,i)=>i);
  // ShadowPlay's separate tracks are game + mic with no mix track, so both belong in the clip
  if(n===2&&/\.DVR\./i.test(files[idx].name)&&!a.some(t=>t.name))return [0,1];
  // otherwise follow the file's own default flags; if they don't single anything out, use track 1
  const flagged=a.map((t,i)=>t.default?i:-1).filter(i=>i>=0);
  return flagged.length&&flagged.length<n?flagged:[0];
}
function clipInitFile(){
  if(clip.aSel==null)clip.aSel=defaultAudio();
}
function clipResetRange(){
  clip.s=0;clip.e=v.duration||0;
  clip.file=files[idx].path;clip.aSel=null;
}
function clipOpen(on){
  if(idx<0)return;
  if(typeof on!=='boolean')on=!clip.on;
  if(!on&&clip.busy)return;
  if(on)closeOthers('clip');
  clip.on=on;P.classList.toggle('clipping',on);cbox.hidden=!on;$('#clipb').classList.toggle('on',on);
  if(on){
    if(clip.file!==files[idx].path)clipResetRange();
    const mb=+S.get('clipMb',20);$('#cmb').value=mb>0?String(mb):'';
    clipRender();idleKick();
    loadProbe().then(()=>{clipInitFile();clipRender()});
    encLoad().catch(()=>{});
    loadFrameTimes();  // the frame timings tell a variable frame rate apart, for the frame-rate choices
  }else applyPreviewAudio();
}
function clipFileChanged(){
  setExtras(0);audMode=null;clip.file=null;
  if(!clip.on||clip.busy)return;
  const go=()=>{clipToForm();clipResetRange();clipRender();loadProbe().then(()=>{clipInitFile();clipRender()})};
  if(isFinite(v.duration)&&v.duration)go();else v.addEventListener('loadedmetadata',go,{once:true});
}
/* Lowest H.264 bitrate (kbps, at 30 fps) at which each resolution is used. From Apple's HLS Authoring
   Specification ladder: the highest rung Apple lists for that size (game footage is hard to compress),
   with 1440p/2160p from Apple's HEVC rungs ÷ 0.75, and 480p using Apple's 540p rung. Apple lists
   720p and up "same as source", so 60 fps rungs are converted with YouTube's 60-vs-30 fps ratio (1.5×). */
const LAD30=[[2160,14933],[1440,7200],[1080,5200],[720,3000],[480,1333],[360,365],[240,145]];
function ladK(h){
  const L=LAD30;
  if(h>=L[0][0])return L[0][1]*(h/L[0][0])**2;
  if(h<=L[L.length-1][0])return L[L.length-1][1]*(h/L[L.length-1][0])**2;
  for(let i=0;i<L.length-1;i++){const [h1,k1]=L[i],[h2,k2]=L[i+1];if(h<=h1&&h>=h2){const t=Math.log(h/h2)/Math.log(h1/h2);return k2*(k1/k2)**t}}
  return L[L.length-1][1];
}
// YouTube's recommended bitrates for 60 fps are 1.5× those for 30 fps: each doubling of frame rate costs 1.5×
const fpsK=f=>1.5**Math.log2(Math.max(1,f)/30);
function plan(o={}){
  const fmt=curFmt(),src=clipSrc(),dur=Math.max(0.05,clip.e-clip.s);
  const mb=parseFloat(String($('#cmb').value).replace(',','.')),maxB=(mb>0?mb:0)*1e6,noLimit=!(maxB>0),ar=src.w/src.h;
  const resSel=o.res||qRes(),fpsSel=o.fps||qFps(),custom=isCustom();
  const hs=[src.h,...RES.filter(h=>h<src.h)];
  const aSel=clipAud();
  if(fmt==='gif'){
    const gl=gifRates(src.fps);
    const h0=resSel==='auto'?Math.min(src.h,480):Math.min(+resSel,src.h);
    const f0=fpsSel==='auto'?(gl.find(x=>x<=20)||gl[gl.length-1]):(gl.find(x=>x<=+fpsSel)||gl[gl.length-1]);
    let h=h0,f=f0;
    const est=(h,f)=>h*h*ar*f*dur*0.1;
    // to fit: Auto drops the frame rate from 20 straight to 10 (both play evenly) and then the resolution; a frame rate you picked stays
    if(!noLimit)for(let i=0;i<20&&est(h,f)>maxB*0.92;i++){
      if(fpsSel==='auto'&&f>10&&gl.includes(10)&&h<=360)f=10;
      else if(h>64)h=Math.max(64,Math.round(h*0.85/2)*2);
      else break;
    }
    const low=!noLimit&&(h<h0*0.75||f<f0*0.6);
    return {fmt,custom,h,f,est:noLimit?est(h,f):Math.min(est(h,f),Math.max(maxB,est(h,f)*0.5)),mb,maxB,noLimit,low,aSel,fpsLocked:fpsSel!=='auto',ok:true};
  }
  // AAC 128 kbps; 96 (the bottom of Twitch's recommended range) when 128 would take over a tenth of a tight budget
  const audK=!noLimit&&maxB*8/1000/dur<1280?96:128,aud=aSel.length?audK:0;
  // the source's own video bitrate, scaled for the output's size, frame rate and codec efficiency
  const eff={h264:1,hevc:0.7,av1:0.6};
  const srcCodec=src.codec.includes('HEVC')?'hevc':src.codec==='AV1'?'av1':'h264';
  const nA=audTracks().length,f0=files[idx],sd=v.duration||dur;
  const srcVk=f0&&sd?Math.max(500,f0.size*8/1000/sd-nA*160):0;
  const needK=(h,f)=>ladK(h)*fpsK(f)*(eff[fmt]||1);
  const capAt=(h,f)=>srcVk?Math.max(300,srcVk*(h*h)/(src.h*src.h)*(f/src.fps)*(eff[fmt]||1)/(eff[srcCodec]||1)*1.15):0;
  let f=fpsSel==='auto'?src.fps:Math.min(+fpsSel,src.fps),h;
  if(noLimit){
    // full resolution and frame rate (or your picks) at about the recording's own bitrate
    h=resSel==='auto'?src.h:Math.min(+resSel,src.h);
    const vk=capAt(h,f)||needK(h,f)*1.5;
    return {fmt,custom,h,f,est:(vk+aud)*1000/8*dur,mb:0,maxB:0,noLimit,low:false,aSel,audK,cap:vk,ok:true};
  }
  const vk=Math.max(30,maxB*8/1000/dur*0.97-aud);
  const fits=x=>vk>=needK(x,f);
  if(resSel==='auto'){
    h=hs.find(fits)||hs[hs.length-1];
    // below 480p, 30 fps: Apple's ladder also caps its small rungs at 30 fps
    if(fpsSel==='auto'&&h<480&&h<src.h&&src.fps>32){f=30;h=hs.find(fits)||hs[hs.length-1]}
  }else h=Math.min(+resSel,src.h);
  const cap=capAt(h,f);
  const use=cap?Math.min(vk,cap):vk;
  const est=(use+aud)*1000/8*dur*1.01;
  // Low quality: the size limit (not the source) leaves under 70% of the bitrate the ladder lists for this resolution
  const sizeLimited=!cap||vk<cap;
  const low=sizeLimited&&vk<needK(h,f)*0.7;
  return {fmt,custom,h,f,est,mb,maxB,noLimit,low,aSel,audK,cap:cap||null,ok:true};
}
function chips(id,opts,val){
  // the nearest option is lit: a GIF made to fit can land between sizes, and 59.94 fps sources between rates
  val=opts.reduce((a,o)=>Math.abs(o[0]-val)<Math.abs(a[0]-val)?o:a,opts[0])[0];
  $('#'+id).innerHTML=opts.map(([v,l])=>`<button role="radio" aria-checked="${v===val}" class="${v===val?'on':''}" data-v="${esc(v)}">${esc(l)}</button>`).join('');
}
/* Frame rates you can pick: the source's own rate and the ones that keep every 2nd, 3rd… frame, so
   motion stays even (60: 60, 30, 20, 15). GIF keeps its own list, since it times frames in hundredths. */
function fpsChoices(src,fmt){
  if(fmt==='gif')return gifRates(src.fps);
  const r=Math.round(src.fps*1000)/1000,l=[r];
  // an unusual rate (a recorder that captured as fast as it could, e.g. 35.218): halving it gives nothing
  // useful, so the choices below it are standard rates
  const std=STD_FPS.some(x=>Math.abs(r-x)/x<0.002||Math.abs(r*1.001-x)/x<0.002);
  if(!std)return [r,...[60,30,15,10].filter(x=>x<r*0.97)].slice(0,4);
  for(let n=2;n<=8&&l.length<4;n++){const x=r/n,xi=Math.round(x);
    if(x<10)break;
    if(Math.abs(x-xi)<0.01*n||n===2)l.push(Math.round(x*1000)/1000)}
  return l;
}
/* Where this format will be encoded, and the hover text that says why. */
function encInfo(fmt){
  const e=clip.enc;if(!e||!e.ffmpeg)return null;
  if(fmt==='gif')return null;  // GIFs are always made on the CPU, so there's nothing to say
  const f=e[fmt]||{};
  if(f.hw)return {gpu:true,tip:'Using your graphics card'};
  // a card that's there but failed is the one case the user can fix, so it's marked
  if(f.reason==='failed')return {gpu:false,warn:true,tip:"Your graphics card didn't respond. See Diagnostics in About."};
  return {gpu:false,tip:f.reason==='unsupported'?`Your graphics card doesn't support ${FMTN[fmt]}`:'No compatible graphics card'};
}
function renderAud(fmt){
  const box=$('#caud'),a=audTracks(),sel=clip.aSel||[];
  if(fmt==='gif'||!a.length){box.innerHTML='';return}
  const dvr=/\.DVR\./i.test(files[idx].name)&&a.length===2&&!a.some(t=>t.name);
  box.innerHTML='<div class="cbl">Audio</div><div class="trks">'+a.map((t,i)=>{
    const nm=t.name?` <i>· ${esc(t.name)}</i>`:dvr?` <i>· ${i?'mic':'game'}</i>`:'';
    const sub=[chans(t.channels),t.sample_rate?+(t.sample_rate/1000).toFixed(1)+' kHz':null,t.codec].filter(Boolean).join(' · ');
    return `<div class="trk"><label><input type="checkbox" data-a="${i}" ${sel.includes(i)?'checked':''}><span class="tn"><b>Track ${i+1}${nm}</b><small>${esc(sub)}</small></span></label></div>`;
  }).join('')+'</div>';
}
/* while clipping, play only the ticked tracks; extra tracks play from hidden audio elements kept in sync */
const extras=[];let audMode=null,syncT=0;
function setExtras(n){
  extras.splice(0).forEach(x=>{x.pause();x.removeAttribute('src');x.load()});
  for(let k=0;k<n;k++){
    const a=document.createElement('audio');a.preload='auto';a.src=v.currentSrc;a.muted=true;a.dataset.on='';
    a.addEventListener('loadedmetadata',()=>{const at=a.audioTracks;if(at)for(let i=0;i<at.length;i++)at[i].enabled=i===k;a.currentTime=v.currentTime;syncExtras(false)},{once:true});
    extras.push(a);
  }
}
/* keep the extra track players on the video's clock: jump only after a real seek or a big gap,
   otherwise correct small drift by playing slightly faster or slower (pitch is preserved) */
function syncExtras(seek){
  for(const a of extras){
    a.volume=v.volume;a.muted=v.muted||!a.dataset.on;
    if(a.readyState<1)continue;
    const d=a.currentTime-v.currentTime;
    if(seek||Math.abs(d)>0.3){if(Math.abs(d)>0.01)a.currentTime=v.currentTime;a.playbackRate=v.playbackRate}
    else if(!v.paused&&Math.abs(d)>0.03)a.playbackRate=v.playbackRate*(d>0?0.96:1.04);
    else a.playbackRate=v.playbackRate;
    if(v.paused&&!a.paused)a.pause();
    if(!v.paused&&a.paused)a.play().catch(()=>{});
  }
}
function applyPreviewAudio(){
  const at=v.audioTracks,n=at?at.length:0;
  if(!clip.on||!n){
    if(extras.length)setExtras(0);
    if(n&&audMode==='clip')for(let i=0;i<n;i++)at[i].enabled=i===0;
    audMode=null;return;
  }
  if(audMode!=='clip'){
    // every track plays from its own preloaded audio element; the video's own sound is switched off
    for(let i=0;i<n;i++)at[i].enabled=false;
    setExtras(n);audMode='clip';
  }
  const sel=clipAud();
  extras.forEach((a,i)=>{a.dataset.on=sel.includes(i)?'1':''});
  syncExtras(false);
}
v.addEventListener('seeked',()=>{if(extras.length)syncExtras(true)});
['play','pause','ratechange','volumechange'].forEach(ev=>v.addEventListener(ev,()=>{if(extras.length)syncExtras(false)}));
function clipDraw(){
  if(!clip.on)return;const d=v.duration;if(!d)return;
  const a=clip.s/d*100,b=clip.e/d*100;
  const l=$('#cdl'),r=$('#cdr');l.style.left='0';l.style.width=a+'%';r.style.left=b+'%';r.style.width=Math.max(0,100-b)+'%';
  $('#chs').style.left=a+'%';$('#che').style.left=b+'%';
  const ls=$('#cls'),le=$('#cle');ls.textContent=fmt3(clip.s);le.textContent=fmt3(clip.e);
  const W=prog.clientWidth,half=34;
  let xa=Math.max(half,Math.min(W-half,a/100*W)),xb=Math.max(half,Math.min(W-half,b/100*W));
  if(xb-xa<74){const m=Math.max(half+37,Math.min(W-half-37,(xa+xb)/2));xa=m-37;xb=m+37}
  ls.style.left=xa+'px';le.style.left=xb+'px';
}
const mbStr=b=>(b/1e6).toFixed(1)+' MB';
function clipToForm(){clip.done=false;clip.err=null}
function clipRender(){
  if(!clip.on)return;
  const pl=plan(),src=clipSrc(),len=clip.e-clip.s,custom=pl.custom;
  const busy=clip.busy,done=clip.done&&!busy;
  $('#cbtitle').textContent=done?'Done':'Clip';
  $('#crng').textContent=done&&clip.last?mbStr(clip.last.size):(len<60?len.toFixed(1)+' s':fmt3(len));
  $('#cbform').hidden=busy||done;$('#cbfoot').hidden=busy||done;$('#cbprog').hidden=!busy;$('#cbdone').hidden=!done;
  if(busy||done){clipDraw();return}
  $('#cmb').parentNode.classList.toggle('empty',!$('#cmb').value.trim());
  document.querySelectorAll('#cfmt button').forEach(b=>{const on=b.dataset.f===pl.fmt;b.classList.toggle('on',on);b.setAttribute('role','radio');b.setAttribute('aria-checked',on)});
  const cu=$('#ccust'),mb=$('#cmode');cu.hidden=!custom;mb.textContent=custom?'Auto':'Customize';mb.setAttribute('aria-expanded',custom);
  if(custom){
    const hs=[src.h,...RES.filter(h=>h<src.h)];
    chips('cres',hs.map(h=>[String(h),h+'p']),String(pl.h));
    chips('cfps',fpsChoices(src,pl.fmt).map(x=>[String(x),fpsStr(x)]),String(pl.f));
    renderAud(pl.fmt);
  }
  // result, or an error in its place
  const noFf=clip.enc&&!clip.enc.ffmpeg,err=noFf?["Can't export","ffmpeg.exe isn't in the RadClip folder"]:clip.err;
  $('#cerr').hidden=!err;$('#cresult').hidden=noFf;
  if(err){$('#cerrt').textContent=err[0];$('#cerrs').textContent=err[1]}
  $('#crbig').textContent=`${pl.h}p · ${fpsStr(pl.f)} fps`;
  const bd=$('#cbadge');bd.textContent=custom?'CUSTOM':'AUTO';bd.classList.toggle('cu',custom);
  if(custom)delete bd.dataset.tip;else bd.dataset.tip=pl.noLimit?'Quality is set automatically to match the original':'Quality is set automatically to fit the max size';
  $('#crsub').textContent=`${pl.noLimit?'About ':''}${mbStr(pl.est)}`;
  $('#clqb').hidden=!pl.low||noFf;
  applyPreviewAudio();
  const ex=$('#cexp');ex.textContent=clip.err?'Try again':'Export';ex.disabled=noFf||len<0.05;
  clipDraw();
}
function clipTick(t){
  if(extras.length&&!v.paused&&performance.now()-syncT>250){syncT=performance.now();syncExtras(false)}
  if(!clip.on||v.paused||clip.drag)return;
  if(t>=clip.e-0.0005){v.pause();v.currentTime=clip.e}
}
function clipGrab(e){
  if(!clip.on||clip.busy)return false;
  const r=prog.getBoundingClientRect(),d=v.duration;if(!d)return false;
  const x=e.clientX-r.left,xs=clip.s/d*r.width,xe=clip.e/d*r.width,ds=Math.abs(x-xs),de=Math.abs(x-xe);
  if(Math.min(ds,de)>10)return false;
  clip.drag=ds<de||(ds===de&&x<xs)?'s':'e';
  scrub=true;prog.classList.add('drag');prog.setPointerCapture(e.pointerId);
  if(!v.paused)v.pause();
  return true;
}
function clipDragTo(t){
  const d=v.duration,g=fd||1/30;t=Math.max(0,Math.min(d,t));
  if(clip.drag==='s')clip.s=Math.min(t,clip.e-g);else clip.e=Math.max(t,clip.s+g);
  clipToForm();scrubSeek(clip.drag==='s'?clip.s:clip.e);clipRender();
}
function clipSet(w){
  if(idx<0||!isFinite(v.duration))return;
  if(!clip.on)clipOpen(true);
  if(clip.busy)return;
  const t=pos!=null?pos:(cur!=null?cur:v.currentTime),d=v.duration;
  if(w==='s'){clip.s=t;if(clip.e<=t)clip.e=Math.min(d,t+10)}
  else{clip.e=t;if(clip.s>=t)clip.s=Math.max(0,t-10)}
  clipToForm();osd((w==='s'?'Start ':'End ')+fmt3(t));clipRender();
}
async function refreshList(){
  const f=files[idx];if(!f)return;
  try{
    const t=await invoke('open_target',{path:f.path});
    files=t.files.map(x=>({name:x.name,path:x.path,size:x.size,lastModified:x.mtime}));
    idx=files.findIndex(x=>x.path===f.path);sortFiles();renderList();btnState();
  }catch(e){}
}
async function clipExport(){
  const pl=plan();if(clip.busy||(clip.enc&&!clip.enc.ffmpeg))return;
  const src=clipSrc(),f=files[idx];
  const opts={path:f.path,start:clip.s,end:clip.e,maxMb:pl.noLimit?0:pl.mb,format:pl.fmt,
    height:pl.fmt==='gif'||pl.h<src.h?pl.h:null,
    fps:pl.fmt==='gif'||Math.abs(pl.f-src.fps)>0.01?pl.f:null,
    audio:pl.aSel,audioKbps:pl.audK||128,fpsLocked:!!pl.fpsLocked,srcHeight:src.h,maxVideoKbps:pl.fmt==='gif'?null:pl.cap};
  clip.err=null;clip.busy=true;tipHide();
  if(!v.paused)v.pause();
  // a still of the current frame for the done tile
  try{const c=$('#cthumb'),g=c.getContext('2d');g.fillStyle='#000';g.fillRect(0,0,c.width,c.height);
    const r=Math.min(c.width/(v.videoWidth||16),c.height/(v.videoHeight||9)),w=(v.videoWidth||16)*r,h=(v.videoHeight||9)*r;
    g.drawImage(v,(c.width-w)/2,(c.height-h)/2,w,h)}catch(e){}
  clip.meta={h:pl.h,f:pl.f,fmt:pl.fmt,len:clip.e-clip.s,maxB:pl.noLimit?0:pl.maxB};
  $('#cbbar').style.width='0';$('#cbbar').parentNode.classList.add('ind');
  $('#cbpt').textContent='Exporting';const en=encInfo(pl.fmt);$('#cbps').innerHTML=esc(`${pl.h}p · ${fpsStr(pl.f)} fps · ${FMTN[pl.fmt]}`)+(en?` · <span class="enc${en.warn?' warn':''}" data-tip="${esc(en.tip)}">${en.gpu?'GPU':'CPU'}</span>`:'');
  clipRender();
  try{
    const r=await invoke('clip_export',{opts});
    clip.last=r;clip.saved=null;clip.done=true;
    const m=clip.meta,L=m.len<60?m.len.toFixed(1)+' s':fmt3(m.len);
    $('#cdn').textContent=r.path.split(/[\\/]/).pop();
    $('#cdm').textContent=`${m.h}p · ${fpsStr(m.f)} fps · ${L}`;
    const over=m.maxB&&r.size>m.maxB?r.size-m.maxB:0;
    $('#cover').hidden=!over;$('#cover').textContent=over?mbStr(over)+' over':'';
    $('#ccopy').textContent='Copy';$('#csave').hidden=false;$('#cshow').hidden=true;
  }catch(e){
    const m=String(e);
    if(m!=='cancelled'){
      // ffmpeg's own message, first line, kept short
      let t=m.split('\n').map(x=>x.trim()).filter(Boolean).pop()||m;t=t.replace(/^\[[^\]]*\]\s*/,'');
      clip.err=['Export failed',t.length>90?t.slice(0,88)+'…':t];
    }
  }finally{clip.busy=false;clipRender()}
}
$('#clipb').onclick=()=>clipOpen();
$('#cfmt').onclick=e=>{const b=e.target.closest('[data-f]');if(!b)return;
  const was=curFmt(),now=b.dataset.f;S.set('clipFormat',now);
  // GIF and video sizes differ so much that a fixed resolution doesn't carry over between them
  // a Custom resolution moves to the new kind's starting size (480p for GIF, Auto's pick for video)
  if((was==='gif')!==(now==='gif')&&qRes()!=='auto'){S.set('qRes','auto');S.set('qRes',String(now==='gif'?Math.min(clipSrc().h,480):plan().h))}
  clip.err=null;clipRender()};
$('#cmb').addEventListener('input',e=>{const n=parseFloat(e.target.value.replace(',','.'));S.set('clipMb',n>0?n:0);clip.err=null;clipRender()});
$('#cmb').addEventListener('keydown',e=>{if(e.key==='Escape'||e.key==='Enter'){e.stopPropagation();e.target.blur();if(e.key==='Enter')clipExport()}});
$('#cmbx').onclick=e=>{e.preventDefault();$('#cmb').value='';S.set('clipMb',0);clip.err=null;clipRender()};
/* Customize starts from what Auto picked, so nothing changes until you pick something else; Auto puts
   resolution, frame rate and audio back to automatic. The card is open exactly when it's Custom. */
$('#cmode').onclick=()=>{
  if(isCustom()){S.set('qRes','auto');S.set('qFps','auto');S.set('qFpsGif','auto');clip.aSel=null;clipInitFile()}
  else{const pl=plan();S.set('qRes',String(pl.h));S.set(fpsKey(),String(pl.f))}
  clip.err=null;clipRender();
};
$('#cres').onclick=e=>{const b=e.target.closest('[data-v]');if(!b)return;S.set('qRes',b.dataset.v);clip.err=null;clipRender()};
$('#cfps').onclick=e=>{const b=e.target.closest('[data-v]');if(!b)return;S.set(fpsKey(),b.dataset.v);clip.err=null;clipRender()};
$('#caud').addEventListener('change',e=>{
  const t=e.target;
  if(t.dataset.a!=null){const n=+t.dataset.a;clip.aSel=t.checked?[...new Set([...(clip.aSel||[]),n])].sort((a,b)=>a-b):(clip.aSel||[]).filter(x=>x!==n)}
  else return;
  clipRender();
});
$('#cexp').onclick=clipExport;
$('#ccancel').onclick=()=>invoke('clip_cancel');
$('#cshow').onclick=()=>{if(clip.saved)invoke('show_in_folder',{path:clip.saved}).catch(e=>osd(String(e)))};
let copyT=0;
$('#ccopy').onclick=()=>{if(clip.last)invoke('copy_file',{path:clip.last.path}).then(()=>{const b=$('#ccopy');b.textContent='✓ Copied';clearTimeout(copyT);copyT=setTimeout(()=>b.textContent='Copy',2000)}).catch(e=>osd(String(e)))};
$('#cnew').onclick=()=>{clipToForm();clipRender()};
$('#csave').onclick=async()=>{
  if(!clip.last)return;
  const f=files[idx],ext=clip.last.path.split('.').pop(),sep=f.path.includes('\\')?'\\':'/';
  const stem=f.name.replace(/\.[^.]+$/,'');
  try{
    const to=await invoke('plugin:dialog|save',{options:{title:'Save clip',defaultPath:dirOf(f.path)+sep+stem+'_clip.'+ext,filters:[{name:ext==='gif'?'GIF':'MP4 video',extensions:[ext]}]}});
    if(!to)return;
    await invoke('save_clip',{from:clip.last.path,to});
    clip.saved=to;const parts=to.split(/[\\/]/);$('#cdn').textContent=parts.pop();$('#cdm').textContent='Saved to '+(parts.pop()||'');
    $('#csave').hidden=true;$('#cshow').hidden=false;
    if(dirOf(to).toLowerCase()===dirOf(f.path).toLowerCase())refreshList();
  }catch(e){osd(String(e))}
};
T.event.listen('clip-progress',e=>{
  if(!clip.busy)return;const p=e.payload,pct=Math.round(p.pct*100);
  const bar=$('#cbbar');bar.parentNode.classList.toggle('ind',pct===0);bar.style.width=pct+'%';
  $('#cbpt').textContent='Exporting'+(pct?' · '+pct+'%':'');
});
new ResizeObserver(clipDraw).observe(prog);

/* ---------- about and updates ----------
   At most once every 20 hours (if allowed), ask GitHub for the latest release. A newer one shows the
   "Update available" pill; installing downloads it, checks its signature and restarts into it. */
let appVer='',upd=null,updBusy=false;
const verNewer=(a,b)=>{const x=String(a).replace(/^v/i,'').split('.').map(Number),y=String(b).replace(/^v/i,'').split('.').map(Number);for(let i=0;i<Math.max(x.length,y.length);i++){const p=x[i]||0,q=y[i]||0;if(p!==q)return p>q}return false};
function updStat(a,b){$('#astat').textContent=a||'';$('#astat2').textContent=b||''}
function updShow(){
  $('#wupd').hidden=!upd;
  const n=$('#anotes');n.hidden=!(upd&&upd.notes.trim());n.textContent=upd?upd.notes.trim():'';
  $('#acheck').textContent=upd?'Install and restart':'Check for updates';
  if(upd&&!updBusy)updStat(`Version ${upd.version} is available`,'');
}
async function updCheck(manual){
  if(updBusy)return;updBusy=true;
  if(manual){updStat('Checking…','');$('#acheck').disabled=true}
  try{
    const r=await invoke('check_update');
    S.set('updChecked',Date.now());
    upd=r&&verNewer(r.version,appVer)?r:null;S.set('updFound',upd);
    if(manual&&!upd)updStat('You have the latest version','');
  }catch(e){if(manual)updStat('Couldn\'t check for updates',String(e).split('\n')[0].slice(0,120))}
  finally{updBusy=false;$('#acheck').disabled=false;updShow()}
}
async function updInstall(){
  if(!upd||updBusy)return;updBusy=true;$('#acheck').disabled=true;updStat('Downloading…',`Version ${upd.version}`);
  try{await invoke('install_update',{info:upd});updStat('Installing…','RadClip will restart')}
  catch(e){updBusy=false;$('#acheck').disabled=false;updStat('Update failed',String(e).split('\n')[0].slice(0,140))}
}
function aboutOpen(on){
  $('#about').hidden=!on;diagShow(false);
  if(on){closeOthers('about');$('#aauto').checked=S.get('autoUpdate',true)!==false;if(!updBusy){updStat('','');updShow()}}
}
$('#wupd').onclick=()=>aboutOpen(true);
$('#abx').onclick=()=>aboutOpen(false);
$('#about').addEventListener('click',e=>{if(e.target.id==='about')aboutOpen(false)});
$('#about').addEventListener('keydown',e=>{if(e.key==='Escape'){e.stopPropagation();aboutOpen(false)}});
$('#aauto').onchange=e=>S.set('autoUpdate',e.target.checked);
$('#acheck').onclick=()=>upd?updInstall():updCheck(true);
$('#agh').onclick=()=>invoke('open_external',{what:'github'}).catch(fail);
$('#alic').onclick=()=>invoke('open_external',{what:'notices'}).catch(fail);
/* ---------- Diagnostics (in About) ---------- */
// The encoder tests run once, a few seconds after start, so the Diagnostics link can turn amber
let diagCache=null;
const encLoad=()=>clip.enc?Promise.resolve(clip.enc):invoke('clip_encoders').then(e=>(clip.enc=e,diagLink(),clipRender(),e));
setTimeout(()=>encLoad().catch(()=>{}),3000);
// rows for each format: [name, value, state, note, error]
function diagRows(e){
  const r=[];
  for(const f of ['h264','hevc','av1']){
    const x=e[f]||{};
    if(x.hw)r.push([FMTN[f],x.vendor,'ok']);
    else if(x.reason==='failed')r.push([FMTN[f],'CPU','warn',`Your ${x.failed_vendor} graphics card didn't respond.`,x.error]);
    else r.push([FMTN[f],'CPU','gr',x.reason==='unsupported'?`Your graphics card doesn't support ${FMTN[f]} encoding.`:'No compatible graphics card found.']);
  }
  return r;
}
const diagBad=e=>!e.ffmpeg||diagRows(e).some(x=>x[2]==='warn');
function diagLink(){const b=$('#adg');b.classList.toggle('warn',!!clip.enc&&diagBad(clip.enc))}
const FOLDI='<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/></svg>';
function adRow(k,v,st,note,err,right){
  return `<div class="adr ${st}"><i></i><div><div class="adk"><b>${esc(k)}</b>${right||`<span>${esc(v)}</span>`}</div>${note||err?`<div class="adn">${esc(note||'')}${err?`<code>${esc(err)}</code>`:''}</div>`:''}</div></div>`;
}
function diagRender(){
  const e=clip.enc,c=diagCache;let h='';
  if(!e){$('#adrows').innerHTML='<div class="adn">Checking…</div>';return}
  h+=e.ffmpeg?adRow('ffmpeg',e.version,'ok'):adRow('ffmpeg','Missing','warn',"ffmpeg.exe isn't in the RadClip folder.");
  if(e.ffmpeg){h+='<div class="adsec">Encoding</div>';for(const x of diagRows(e))h+=adRow(...x)}
  h+='<div class="adsec">Storage</div>';
  h+=adRow('Thumbnail cache','','gr',c?`${c.videos.toLocaleString()} video${c.videos===1?'':'s'} · ${mbStr(c.bytes)}`:'',null,`<button class="cmode" id="adopen">${FOLDI}Open folder</button>`);
  $('#adrows').innerHTML=h;
}
function diagShow(on){
  $('#amain').hidden=on;$('#adiag').hidden=!on;
  if(!on)return;
  diagRender();
  encLoad().then(diagRender).catch(()=>{});
  invoke('cache_info').then(c=>{diagCache=c;diagRender()}).catch(()=>{});
}
function diagText(){
  const e=clip.enc||{},c=diagCache,L=[`RadClip ${appVer||''}`.trim(),`ffmpeg: ${e.ffmpeg?e.version:'missing'}`];
  if(e.ffmpeg){
    for(const x of diagRows(e))L.push(`${x[0]}: ${x[1]}${x[3]?' ('+x[3]+')':''}`);
    for(const t of e.tests||[])L.push(`  ${t.name}: ${t.status}${t.error?' - '+t.error:''}`);
  }
  if(c)L.push(`Thumbnail cache: ${c.videos} videos, ${mbStr(c.bytes)}`);
  return L.join('\n');
}
$('#adg').onclick=()=>diagShow(true);
$('#adback').onclick=()=>diagShow(false);
$('#adcopy').onclick=()=>navigator.clipboard.writeText(diagText()).then(()=>{const b=$('#adcopy');b.textContent='✓ Copied';setTimeout(()=>b.textContent='Copy details',2000)},fail);
$('#adrows').addEventListener('click',e=>{if(e.target.closest('#adopen'))invoke('open_cache_folder').catch(fail)});
invoke('app_version').then(v=>{
  appVer=v;$('#aver').textContent='Version '+v;
  const f=S.get('updFound',null);if(f&&verNewer(f.version,v)){upd=f;updShow()}
  if(S.get('autoUpdate',true)!==false&&Date.now()-(+S.get('updChecked',0))>20*3600e3)setTimeout(()=>updCheck(false),6000);
}).catch(()=>{});

/* ---------- right-click menus ---------- */
const ctx=$('#ctx');let ctxItems=[];
function ctxClose(){ctx.classList.remove('on');ctxItems=[]}
function ctxOpen(x,y,items){
  ctxItems=items.filter(Boolean);
  ctx.innerHTML=ctxItems.map((it,i)=>it==='-'?'<div class="csep"></div>':
    `<button role="menuitem" data-i="${i}" ${it.disabled?'disabled':''}><span class="cl">${it.check!=null?`<i class="cchk${it.check?' on':''}"></i>`:''}${esc(it.label)}</span>${it.key?`<kbd>${esc(it.key)}</kbd>`:''}</button>`).join('');
  ctx.classList.add('on');
  const w=ctx.offsetWidth,h=ctx.offsetHeight;
  ctx.style.left=Math.max(4,Math.min(x,innerWidth-w-4))+'px';
  ctx.style.top=Math.max(4,y+h>innerHeight-4?y-h:y)+'px';
  const first=ctx.querySelector('button:not([disabled])');if(first)first.focus({preventScroll:true});
}
ctx.addEventListener('click',e=>{const b=e.target.closest('[data-i]');if(!b||b.disabled)return;const it=ctxItems[+b.dataset.i];ctxClose();if(it&&it.run)it.run()});
ctx.addEventListener('keydown',e=>{
  const bs=[...ctx.querySelectorAll('button:not([disabled])')],i=bs.indexOf(document.activeElement);
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();e.stopPropagation();const n=bs[(i+(e.key==='ArrowDown'?1:-1)+bs.length)%bs.length];if(n)n.focus()}
  else if(e.key==='Escape'){e.preventDefault();e.stopPropagation();ctxClose()}
});
addEventListener('pointerdown',e=>{if(!e.target.closest('#ctx'))ctxClose()},true);
addEventListener('blur',ctxClose);addEventListener('resize',ctxClose);

const fail=e=>osd(String(e&&e.message||e));
const copyText=t=>navigator.clipboard.writeText(t).then(()=>osd('Copied'),fail);
function frameCanvas(){
  const c=document.createElement('canvas');c.width=v.videoWidth;c.height=v.videoHeight;
  c.getContext('2d').drawImage(v,0,0);return c;
}
// timestamp for file names, e.g. 0-41.300 or 1-02-03.300 (no colons: not allowed in Windows file names)
const stampName=()=>{const t=Math.max(0,cur!=null?cur:v.currentTime),h=Math.floor(t/3600),m=Math.floor(t%3600/60),sec=(t%60).toFixed(3).padStart(6,'0');return h?`${h}-${String(m).padStart(2,'0')}-${sec}`:`${m}-${sec}`};
function copyFrame(){
  if(!v.videoWidth)return;
  const blob=new Promise((ok,no)=>{try{frameCanvas().toBlob(b=>b?ok(b):no(new Error("Couldn't capture the frame")),'image/png')}catch(e){no(e)}});
  navigator.clipboard.write([new ClipboardItem({'image/png':blob})]).then(()=>osd('Frame copied'),fail);
}
async function saveFrame(){
  const f=files[idx];if(!f||!v.videoWidth)return;
  const sep=f.path.includes('\\')?'\\':'/',stem=f.name.replace(/\.[^.]+$/,'');
  try{
    const blob=await new Promise((ok,no)=>frameCanvas().toBlob(b=>b?ok(b):no(new Error("Couldn't capture the frame")),'image/png'));
    const to=await invoke('plugin:dialog|save',{options:{title:'Save frame',defaultPath:dirOf(f.path)+sep+`${stem}_${stampName()}.png`,filters:[{name:'PNG image',extensions:['png']}]}});
    if(!to)return;
    await invoke('save_frame',new Uint8Array(await blob.arrayBuffer()),{headers:{'x-path':encodeURIComponent(to)}});
    osd('Frame saved');
  }catch(e){fail(e)}
}
function textMenu(el,x,y){
  const sel=el.selectionStart!==el.selectionEnd;
  const put=t=>{el.focus();el.setRangeText(t,el.selectionStart,el.selectionEnd,'end');el.dispatchEvent(new Event('input',{bubbles:true}))};
  ctxOpen(x,y,[
    {label:'Cut',key:'Ctrl+X',disabled:!sel,run:()=>{const t=el.value.slice(el.selectionStart,el.selectionEnd);navigator.clipboard.writeText(t).then(()=>put(''),fail)}},
    {label:'Copy',key:'Ctrl+C',disabled:!sel,run:()=>navigator.clipboard.writeText(el.value.slice(el.selectionStart,el.selectionEnd)).catch(fail)},
    {label:'Paste',key:'Ctrl+V',run:()=>invoke('clipboard_text').then(t=>put(el.id==='cmb'?t.replace(/[^\d.,]/g,''):t),fail)},
    '-',
    {label:'Select all',key:'Ctrl+A',disabled:!el.value,run:()=>{el.focus();el.select()}},
  ]);
}
addEventListener('contextmenu',e=>{
  e.preventDefault();
  const t=e.target,x=e.clientX,y=e.clientY;
  const input=t.closest('input[type=text],input[type=search],textarea');
  if(input)return textMenu(input,x,y);
  const li=t.closest('.it[data-i]');
  if(li){
    const f=files[+li.dataset.i];if(!f)return;
    return ctxOpen(x,y,[
      {label:'Play',run:()=>load(+li.dataset.i)},
      '-',
      {label:'Show in folder',run:()=>invoke('show_in_folder',{path:f.path}).catch(fail)},
      {label:'Copy file',run:()=>invoke('copy_file',{path:f.path}).then(()=>osd('Copied'),fail)},
      {label:'Copy file path',run:()=>copyText(f.path)},
    ]);
  }
  if(!P.contains(t)||t.closest('.controls,.clipbox,.infop,.wbar'))return ctxClose();
  if(idx<0)return ctxOpen(x,y,[
    {label:'Open file…',run:()=>$('#pickF').click()},
    {label:'Open folder…',run:()=>$('#pick1').click()},
    '-',
    {label:'About RadClip',run:()=>aboutOpen(true)},
  ]);
  const f=files[idx],ready=!!v.videoWidth;
  ctxOpen(x,y,[
    {label:'Loop',check:!auto&&loopOne,run:()=>!auto&&loopOne?setModes({loopOne:false}):setModes({auto:false,loopOne:true})},
    '-',
    {label:'Copy frame',disabled:!ready,run:copyFrame},
    {label:'Save frame as…',disabled:!ready,run:saveFrame},
    '-',
    {label:'Show in folder',run:()=>invoke('show_in_folder',{path:f.path}).catch(fail)},
    {label:'Copy file',run:()=>invoke('copy_file',{path:f.path}).then(()=>osd('Copied'),fail)},
    {label:'Copy file path',run:()=>copyText(f.path)},
    '-',
    {label:'About RadClip',run:()=>aboutOpen(true)},
  ]);
});

/* ---------- keyboard ---------- */
addEventListener('pointerup',e=>{if(e.pointerType!=='mouse')return;const b=document.activeElement;if(b&&b.matches('.controls button,.wb,.side button,.clipbox button,.clipbox input[type=checkbox]'))b.blur()});
document.addEventListener('keyup',e=>{if((e.key===','&&held<0)||(e.key==='.'&&held>0))holdEnd()});
document.addEventListener('keydown',e=>{
  if(e.ctrlKey||e.metaKey||e.altKey)return;
  const tg=e.target;
  if(tg.matches('select,textarea,input:not([type=range])'))return;
  const k=e.key.length===1?e.key.toLowerCase():e.key;
  if(tg.matches('input[type=range]')&&k.startsWith('Arrow'))return;
  let h=true;
  switch(k){
    case ' ':case 'k':toggle();break;
    case 'j':seekBy(-10);break;
    case 'l':seekBy(10);break;
    case 'ArrowLeft':seekBy(-5);break;
    case 'ArrowRight':seekBy(5);break;
    case 'ArrowUp':v.muted=false;v.volume=Math.min(1,v.volume+.05);osd(Math.round(v.volume*100)+'%');break;
    case 'ArrowDown':v.volume=Math.max(0,v.volume-.05);osd(Math.round(v.volume*100)+'%');break;
    case ',':if(!e.repeat)holdStart(-1);break;
    case '.':if(!e.repeat)holdStart(1);break;
    case '<':bumpRate(-1);break;
    case '>':bumpRate(1);break;
    case 'n':go(1);break;
    case 'p':go(-1);break;
    case 'f':fullscreen();break;
    case 'm':v.muted=!v.muted;break;
    case 'Home':seekTo(0);break;
    case 'End':seekTo(v.duration);break;
    case 'i':showInfo();break;
    case 'c':clipOpen();break;
    case '[':clipSet('s');break;
    case ']':clipSet('e');break;
    case 'Escape':if(!$('#about').hidden)aboutOpen(false);else if(menu.classList.contains('on'))menu.classList.remove('on');else if(smenu.classList.contains('on'))smenu.classList.remove('on');else if(!infop.hidden)showInfo(false);else if(clip.on&&!clip.busy)clipOpen(false);else if($('#app').classList.contains('showside'))side(false);else if(fsOn)fullscreen(false);else h=false;break;
    default:if(/^[0-9]$/.test(k)&&isFinite(v.duration))seekTo(v.duration*(+k)/10);else h=false;
  }
  if(h){e.preventDefault();idleKick()}
});

menuUI();volUI();btnState();renderList();fsUI();ui();
