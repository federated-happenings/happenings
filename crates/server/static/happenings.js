/* happenings: reference templates and the tear interaction. No dependencies.
   The server renders the same markup; without this script the stubs are plain form buttons. */
(function(){
var P={Konzert:"M9 3v11.3A3.5 3.5 0 1 0 11 17.5V8h8V3Z",Party:"M3 3h18l-8 9v7h4v2H7v-2h4v-7Z",Treff:"M2 3h14v9H8l-4 4v-4H2ZM18 8h4v9h-2v3l-3-3h-6v-3h7Z",Film:"M3 3h18v18H3ZM5 5v2h2V5Zm0 4v2h2V9Zm0 4v2h2v-2Zm0 4v2h2v-2ZM17 5v2h2V5Zm0 4v2h2V9Zm0 4v2h2v-2Zm0 4v2h2v-2Z",Workshop:"M4 7l5-4 3 3-1.5 1.5L21 18l-3 3L7.5 10.5 6 12Z",Lesung:"M2 5c3-1 6-1 9 1v14c-3-2-6-2-9-1ZM22 5c-3-1-6-1-9 1v14c3-2 6-2 9-1Z",Markt:"M2 10l2-6h16l2 6c0 1.5-1.2 2.5-2.5 2.5S17 11.5 17 10c0 1.5-1.2 2.5-2.5 2.5S12 11.5 12 10c0 1.5-1.2 2.5-2.5 2.5S7 11.5 7 10c0 1.5-1.2 2.5-2.5 2.5S2 11.5 2 10ZM4 14h16v7H4Z",Ausstellung:"M2 3h20v18H2ZM6 7v10h12V7Z"};
var S={Konzert:"loud",Party:"loud",Film:"watch",Lesung:"watch",Ausstellung:"watch",Treff:"join",Workshop:"join",Markt:"join"};
var L={yes:"Ja",maybe:"Vielleicht",no:"Nein",going:"Dabei",back:"Ändern",off:"Abgerissen"};
function esc(s){return String(s==null?"":s).replace(/[&<>"]/g,function(c){return{"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"}[c]})}
function pic(k){return P[k]?'<svg class="hp-pic" viewBox="0 0 24 24" aria-hidden="true"><path fill-rule="evenodd" d="'+P[k]+'"/></svg>':""}
/* The server measures the letters (happenings_poster::widths); here an average has to do. */
function fit(t){
  var words=String(t).split(/\s+/),out=[],least=Math.max.apply(null,words.map(function(w){return w.length})),last=99;
  for(var room=least;room<=String(t).length;room++){
    var n=1,at=-1;words.forEach(function(w){if(at+1+w.length>room){n++;at=w.length}else at+=1+w.length});
    if(n<last&&n<=12){last=n;out.push("--w"+n+":"+(room*.47).toFixed(2))}
  }
  return out.join(";");
}
function stubs(a,title){
  var b=function(v){return'<button class="hp-stub" name="answer" value="'+v+'" aria-label="'+L[v]+": "+esc(title)+'">'+L[v]+"</button>"};
  var z='<button class="hp-back" name="answer" value="open">'+L.back+"</button>";
  if(a==="yes")return'<span class="hp-gap"><b>'+L.going+"</b>"+z+"</span>";
  if(a==="maybe")return'<span class="hp-stub hp-hang">'+L.maybe+'</span><span class="hp-gap" style="justify-content:flex-end">'+z+"</span>";
  if(a==="no")return'<span class="hp-gap"><span>'+L.off+"</span>"+z+"</span>";
  return b("yes")+b("maybe")+b("no");
}
/* Contrast check for a guest's two colours (#rrggbb): below 4.5:1 the ink becomes black or white. */
function lum(h){var v=[1,3,5].map(function(i){var x=parseInt(h.slice(i,i+2),16)/255;return x<=.04045?x/12.92:Math.pow((x+.055)/1.055,2.4)});return .2126*v[0]+.7152*v[1]+.0722*v[2]}
function ratio(a,b){a=lum(a);b=lum(b);return(Math.max(a,b)+.05)/(Math.min(a,b)+.05)}
function ink(paper,want){return want&&ratio(paper,want)>=4.5?want:ratio(paper,"#000000")>=ratio(paper,"#ffffff")?"#000000":"#ffffff"}
function look(e){return e.paper?";--gp:"+e.paper+";--gi:"+ink(e.paper,e.ink):""}
function ticket(e){
  var paste=e.moved?'<p class="hp-paste"><span>'+esc(e.moved)+"</span><i>neu, "+esc(e.movedTime||e.time)+"</i></p>":e.off?'<p class="hp-paste">Abgesagt</p>':"";
  var when=e.moved?'<p class="hp-was">statt '+esc(e.date)+", "+esc(e.time)+"</p>":'<p class="hp-when"><span>'+esc(e.date)+"</span><span>"+esc(e.time||"")+"</span></p>";
  var art=e.size==="a4"&&e.art||"";
  var head='<p class="hp-head"><span>'+(e.mark?e.mark+'<span class="hp-sr">'+esc(e.venue)+"</span>":esc(e.venue))+"</span>"+pic(e.kind)+"</p>";
  return'<article class="hp-ticket" data-size="'+(e.size||"a6")+'" data-stock="'+(S[e.kind]||"")+'" data-answer="'+(e.answer||"open")+'" data-title="'+esc(e.title)+'" style="'+look(e).slice(1)+'"><div class="hp-sheet">'+art+head+'<h3 class="hp-title"><span class="hp-fit" style="'+fit(e.title)+'">'+esc(e.title)+"</span></h3>"+(e.sub?'<p class="hp-sub">'+esc(e.sub)+"</p>":"")+(e.why?'<p class="hp-why">'+esc(e.why)+"</p>":"")+paste+when+'<p class="hp-facts"><span>'+esc(e.kind)+", "+esc(e.km)+"</span><span>"+esc(e.price)+"</span></p>"+(e.href?'<a class="hp-link" href="'+esc(e.href)+'" aria-label="'+esc(e.title)+'"></a>':"")+'</div><form class="hp-stubs" method="post" aria-live="polite">'+(e.off?'<span class="hp-gap"><span>Findet nicht statt</span></span>':stubs(e.answer,e.title))+"</form></article>";
}
function line(e){
  var y=e.answer,d=String(e.date).split(" ");
  return'<li class="hp-line" data-stock="'+(S[e.kind]||"")+'" data-answer="'+(e.answer||"open")+'" data-title="'+esc(e.title)+'" style="'+look(e).slice(1)+'"><span class="hp-line-when">'+esc(d[1])+(e.off?'<span class="hp-tag">abgesagt</span>':"<small"+(d[0]==="bis"?' style="order:-1"':"")+">"+esc(d[0])+(e.time?" "+esc(e.time):"")+"</small>")+'</span><span class="hp-line-main"><b>'+link(e)+"</b><small>"+esc(e.kind)+", "+esc(e.venue)+'</small><span class="hp-far">'+esc(e.km)+"<br>"+esc(e.price)+'</span></span><form method="post" aria-live="polite">'+(e.off?"":lineStub(y,e.title))+"</form></li>";
}
function link(e){return e.href?'<a class="hp-link" href="'+esc(e.href)+'">'+esc(e.title)+"</a>":esc(e.title)}
function lineStub(y,t){return y&&y!=="open"?'<span class="hp-gap"><b>'+(y==="yes"?L.going:L[y])+'</b><button class="hp-back" name="answer" value="open">'+L.back+"</button></span>":'<button class="hp-stub" name="answer" value="yes" aria-label="Ja: '+esc(t)+'">Ja</button>'}
/* The column. Posters sit on a cylinder seen slightly from above, like the two rings in the mark:
   a point at angle t is drawn at x = 1544 + 123 sin t, y = y0 + 21 cos t. */
var POSTERS=[
{a:0,w:58,y:1374,h:300,c:"stock-loud",i:[[5,44,26,62],[5,30,104,30],[5,20,238,26]]},
{a:4,w:50,y:1696,h:112,c:"paper",i:[[5,34,24,24],[5,24,60,18]]},
{a:68,w:46,y:1400,h:392,c:"tear",i:[[5,36,30,150],[5,22,330,30]]},
{a:122,w:64,y:1374,h:232,c:"stock-watch",i:[[6,46,28,46],[6,34,90,28]]},
{a:128,w:44,y:1630,h:178,c:"stock-join",i:[[5,32,24,52],[5,20,126,24]]},
{a:196,w:50,y:1382,h:408,c:"#ff9fc6",i:[[6,36,30,70],[6,28,118,70],[6,18,346,28]]},
{a:254,w:44,y:1374,h:210,c:"stock-join",i:[[5,30,26,56]]},
{a:252,w:52,y:1608,h:200,c:"stock-loud",i:[[6,38,24,70],[6,22,144,26]]},
{a:310,w:42,y:1390,h:396,c:"stock-watch",i:[[5,30,30,120],[5,20,330,30]]}];
function patch(a,w,y,h,f){
  a=((a%360)+540)%360-180;var o="";
  [a,a-360].forEach(function(s){var l=Math.max(-90,s),r=Math.min(90,s+w),k=Math.PI/180;if(r-l<.3)return;
    var x=function(t){return(1544+123*Math.sin(t*k)).toFixed(1)},v=function(t,b){return(b+21*Math.cos(t*k)).toFixed(1)};
    o+='<path d="M'+x(l)+" "+v(l,y)+"A123 21 0 0 0 "+x(r)+" "+v(r,y)+"L"+x(r)+" "+v(r,y+h)+"A123 21 0 0 1 "+x(l)+" "+v(l,y+h)+'Z" fill="'+(f.charAt(0)==="#"?f:"var(--"+f+")")+'"/>'});
  return o;
}
function column(svg,angle){
  var g=svg&&svg.querySelector(".turn");if(!g)return;
  var fine=svg.getBoundingClientRect().height>90; /* print on the posters only where it can be read */
  g.innerHTML=POSTERS.map(function(p){return patch(p.a+angle,p.w,p.y,p.h,p.c)+(fine?p.i:[]).map(function(b){return patch(p.a+angle+b[0],b[1],p.y+b[2],b[3],p.c==="paper"?"ink":"on-stock")}).join("")}).join("");
}
function calm(){return matchMedia("(prefers-reduced-motion: reduce)").matches}
/* The holes of a row run over all its stubs. Once a stub moves it needs to know which are its own. */
function punch(b){
  var f=b.closest(".hp-stubs");if(!f)return;var w=f.clientWidth,p=w/Math.round(w/10);f.style.setProperty("--p",p+"px");
  f.querySelectorAll(".hp-stub").forEach(function(s){s.style.setProperty("--at",-s.offsetLeft+"px")})}
/* opts.tear(ticket, stub, value) may move the stub itself and says when the answer can go out.
   opts.answer(ticket, value): lets a server decide. It returns a promise of the new element. */
function wire(root,opts){
  root=root||document;opts=opts||{};
  root.addEventListener("submit",function(ev){if(ev.target.closest(".hp-ticket:not(.hp-ask),.hp-line"))ev.preventDefault()});
  root.addEventListener("click",function(ev){
    var b=ev.target.closest('button[name=answer]');if(!b)return;
    var t=b.closest(".hp-ticket,.hp-line");if(!t||t.dataset.busy)return;
    ev.preventDefault();
    var a=b.value,f=b.closest("form"),isLine=t.classList.contains("hp-line");
    var done=function(){
      if(opts.answer){opts.answer(t,a).then(function(n){var g=n&&!b.dataset.pulled&&n.querySelector("form button");if(g)g.focus({preventScroll:true})},function(){delete t.dataset.busy;t.classList.remove("hp-swipe","hp-settle","hp-loose");b.style.transform=b.style.clipPath=b.style.visibility=t.style.visibility="";b.classList.remove("hp-torn");if(window.Glass)Glass.crack(b,null);delete b.dataset.pulled});return}
      delete t.dataset.busy;t.dataset.answer=a;f.innerHTML=isLine?lineStub(a,t.dataset.title):stubs(a,t.dataset.title);var n=f.querySelector("button");if(n)n.focus({preventScroll:true});
      t.dispatchEvent(new CustomEvent("happenings:answer",{bubbles:true,detail:{answer:a}}))};
    if(opts.tear&&a!=="open"&&!calm()&&b.animate&&(b.speed||!b.dataset.pulled)&&(a!=="maybe"||t.closest(".disc-poster"))){t.dataset.busy=1;punch(b);opts.tear(t,b,a).then(function(){t.style.zIndex="";done()});return}
    if(a==="open"||calm()||!b.animate||b.dataset.pulled){t.dataset.busy=1;t.style.zIndex="";done();return}
    t.dataset.busy=1;t.style.zIndex=2;punch(b);b.classList.add("hp-torn");
    var hang=a==="maybe";
    b.animate(hang?[{transform:"none",easing:"steps(3)"},{transform:"rotate(9deg)",offset:.75},{transform:"rotate(7deg)"}]:[{transform:"none",opacity:1},{transform:"rotate(9deg)",opacity:1,offset:.45},{transform:"translateY(90px) rotate(24deg)",opacity:0}],{duration:hang?170:420,easing:hang?"linear":"cubic-bezier(.6,0,.9,.4)"}).onfinish=function(){t.style.zIndex="";if(opts.answer&&!hang)b.style.visibility="hidden";done()};
  });
}
/* Tear with the finger on A4: the pane does not bend. A crack runs along the holes while
   the finger pulls, after 28px it breaks off, follows, and counts when let go below. */
function pull(root){
  root=root||document;var s=null;
  root.addEventListener("pointerdown",function(ev){var b=ev.target.closest(".hp-stub[name=answer]"),t=b&&b.closest(".hp-ticket");if(!t||t.dataset.size==="a6"||ev.button)return;s={b:b,x:ev.clientX,y:ev.clientY,id:ev.pointerId,free:false,t:t,way:[]}});
  root.addEventListener("pointermove",function(ev){
    if(!s||ev.pointerId!==s.id)return;var dx=ev.clientX-s.x,dy=ev.clientY-s.y,d=Math.hypot(dx,dy);s.way.push([ev.timeStamp,ev.clientX,ev.clientY]);if(s.way.length>6)s.way.shift();if(d<6)return;
    if(!s.moved){s.moved=true;try{s.b.setPointerCapture(s.id)}catch(e){}punch(s.b);s.b.classList.add("hp-pull");s.t.style.zIndex=3}
    var M=window.Motion;
    if(!s.free&&!s.crack&&M&&!M.calm())s.crack=M.crack(s.b);
    if(s.crack)s.crack.to(d/28);
    if(!s.free&&d>28){s.free=true;if(navigator.vibrate)navigator.vibrate(20);
      if(s.crack){s.b.style.clipPath=s.crack.edge;s.crack.off();M.splinter(s.crack.box,s.b);s.off=s.crack;s.crack=null}}
    if(s.free&&d<14){s.free=false;s.b.style.clipPath="";if(s.off){s.off.end();s.off=null}}
    var k=s.free?1:0;s.b.style.transform="translate("+dx*k+"px,"+Math.max(-10,dy*k)+"px) rotate("+Math.max(-24,Math.min(24,dx*.08*k+(s.free?4:0)))+"deg)"});
  function end(ev){
    if(!s||ev.pointerId!==s.id)return;var q=s;s=null;if(q.crack)q.crack.end();if(!q.moved)return;if(q.off&&!(q.free&&ev.type==="pointerup"))q.off.end();
    var stop=function(e){if(e.isTrusted){e.stopPropagation();e.preventDefault()}};q.b.addEventListener("click",stop,true);setTimeout(function(){q.b.removeEventListener("click",stop,true)},60);
    if(q.free&&ev.type==="pointerup"){
      /* It keeps the speed of the hand, in pixels a second. */
      var w=q.way[0]||[0,0,0],time=Math.max(16,ev.timeStamp-w[0])/1000;q.b.speed={x:(ev.clientX-w[1])/time,y:(ev.clientY-w[2])/time};
      q.b.dataset.pulled=1;setTimeout(function(){q.b.click();q.b.classList.remove("hp-pull")},calm()?70:0)}
    else{
      var rest=function(){q.b.classList.remove("hp-pull");q.t.style.zIndex=""},from=q.b.style.transform;q.b.style.transform=q.b.style.clipPath="";
      if(calm()||!q.b.animate)rest();else q.b.animate([{transform:from},{transform:"none"}],{duration:110,easing:"cubic-bezier(.2,.7,.3,1)"}).onfinish=rest}}
  root.addEventListener("pointerup",end);root.addEventListener("pointercancel",end);
}
/* Rows are answered by swiping. To the right: maybe, further: yes. To the left: no. The buttons
   in the row do the same, so nobody has to know this. */
function swipe(root,done){
  var s=null;
  function would(dx,w){return dx>w*.42?"yes":dx>w*.17?"maybe":dx<-w*.25?"no":""}
  root.addEventListener("pointerdown",function(ev){
    var t=ev.target.closest(".hp-line");if(!t||ev.pointerType==="mouse"||!ev.isPrimary||t.dataset.busy||!t.querySelector("button[value=yes]"))return;
    s={t:t,x:ev.clientX,y:ev.clientY,id:ev.pointerId,w:Math.min(t.offsetWidth,420)};
  });
  root.addEventListener("pointermove",function(ev){
    if(!s||ev.pointerId!==s.id)return;
    var dx=ev.clientX-s.x,dy=ev.clientY-s.y,t=s.t;
    if(!s.on){
      if(Math.abs(dx)<10)return;if(Math.abs(dy)>Math.abs(dx)){s=null;return}
      s.on=true;t.dataset.held=1;try{t.setPointerCapture(s.id)}catch(e){}t.classList.remove("hp-settle","hp-home");t.classList.add("hp-swipe");
    }
    var a=would(dx,s.w);
    if(a!==s.a){s.a=a;t.classList.toggle("hp-loose",!!a);t.dataset.would=a;if(a&&navigator.vibrate)navigator.vibrate(12)}
    t.dataset.side=dx<0?"left":"right";t.dataset.say=L[a||(dx<0?"no":"maybe")];
    t.style.setProperty("--dx",dx+"px");
  });
  function end(ev){
    if(!s||ev.pointerId!==s.id)return;var q=s,t=s.t;s=null;if(!q.on)return;delete t.dataset.held;
    var stop=function(e){if(e.isTrusted){e.stopPropagation();e.preventDefault()}};t.addEventListener("click",stop,true);setTimeout(function(){t.removeEventListener("click",stop,true)},60);
    var a=ev.type==="pointerup"&&q.a;t.classList.add("hp-settle");t.classList.toggle("hp-home",!a);
    t.style.setProperty("--dx",a?(a==="no"?-1:1)*t.offsetWidth+"px":"0px");
    setTimeout(function(){
      if(!a){if(!t.dataset.busy&&!t.dataset.held)t.classList.remove("hp-swipe","hp-settle","hp-loose","hp-home");return}
      var b=t.querySelector("button[value="+a+"]");if(b){b.dataset.pulled=1;b.click();if(done)done()}
    },calm()?0:a?150:130);
  }
  root.addEventListener("pointerup",end);root.addEventListener("pointercancel",end);
}
window.Happenings={pull:pull,swipe:swipe,column:column,ink:ink,contrast:ratio,ticket:ticket,line:line,stubs:stubs,pictogram:pic,fit:fit,stocks:S,pictograms:P,wire:wire};
})();
