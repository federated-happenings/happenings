/* Motion: between hand and screen. Paper has weight, so what a finger throws keeps its speed and
   falls; what the page does itself is quick and comes to rest like a spring. See DESIGN.md, Motion.
   Nothing waits for a movement: copies of the paper fly, the page below has moved on already.
   With reduced motion none of this runs. */
(function(){
"use strict";
function calm(){return matchMedia("(prefers-reduced-motion: reduce)").matches||!Element.prototype.animate}
/* The same two springs as in happenings.css: a lively one for small things, a calm one for large. */
var css=function(name,other){var v=getComputedStyle(document.documentElement).getPropertyValue(name).trim();return v&&window.CSS&&CSS.supports("transition-timing-function",v)?v:other};
var ease={get spring(){return css("--spring","cubic-bezier(.3,1.6,.5,1)")},get settle(){return css("--settle","cubic-bezier(.2,.9,.2,1)")}};
function buzz(ms){if(navigator.vibrate&&!calm())try{navigator.vibrate(ms)}catch(e){}}
function run(e,frames,o){if(!e||calm())return Promise.resolve();return e.animate(frames,o).finished.catch(function(){})}
function inView(r){return r.width&&r.bottom>0&&r.top<innerHeight&&r.right>0&&r.left<innerWidth}

/* A copy of a sheet, or only of one of its stubs, above the page. The original can go. */
function copy(t,stub){
  var r=t.getBoundingClientRect(),g=t.cloneNode(!stub),c=g;
  if(stub){
    var form=stub.closest("form"),f=form.cloneNode(false),q=form.getBoundingClientRect();c=stub.cloneNode(true);
    f.style.cssText+=";position:absolute;margin:0;display:block;left:"+(q.left-r.left)+"px;top:"+(q.top-r.top)+"px;width:"+q.width+"px;height:"+q.height+"px";
    c.style.cssText+=";position:absolute;visibility:visible;left:"+stub.offsetLeft+"px;top:"+stub.offsetTop+"px;width:"+stub.offsetWidth+"px;height:"+stub.offsetHeight+"px";
    c.classList.add("hp-torn");f.appendChild(c);g.appendChild(f);
  }
  g.removeAttribute("data-id");g.removeAttribute("id");g.inert=true;g.setAttribute("aria-hidden","true");g.classList.add("hp-loose-paper");
  g.style.cssText+=";left:"+r.left+"px;top:"+r.top+"px;width:"+r.width+"px;height:"+r.height+"px";
  document.body.appendChild(g);
  return{all:g,part:c};
}
/* Where answers are collected: the entry "Dabei". */
function home(){var g=document.getElementById("going"),s=g&&g.parentNode.querySelector("svg"),r=s&&s.getBoundingClientRect();return r&&inView(r)?r:null}
function count(){var g=document.getElementById("going"),s=g&&g.parentNode.querySelector("svg");run(s,[{transform:"scale(1.5) rotate(-12deg)"},{transform:"none"}],{duration:500,easing:ease.spring})}

/* Off it goes: a yes flies to "Dabei", everything else drops with the speed it had. */
function release(p,at,v,yes){
  var r=p.part.getBoundingClientRect(),to=yes&&home(),k=[],n=18,time=to?560:620,i,s,x,y;
  var write=function(x,y,a,z,o){k.push({transform:"translate("+x.toFixed(1)+"px,"+y.toFixed(1)+"px) rotate("+a.toFixed(1)+"deg) scale("+z.toFixed(3)+")",opacity:o})};
  if(to){
    var ex=at.x+to.left+to.width/2-(r.left+r.width/2)+r.width*.44,ey=at.y+to.top+to.height/2-(r.top+r.height/2)+r.height*.44;
    /* First on in the direction of the throw, then towards the target. */
    var mx=at.x+Math.max(-160,Math.min(160,v.x*.16))+(ex-at.x)*.15,my=Math.min(at.y,ey)-60+Math.max(-80,Math.min(80,v.y*.05));
    for(i=0;i<=n;i++){s=i/n;s=s*s*(3-2*s)*.55+s*s*.45;x=(1-s)*(1-s)*at.x+2*s*(1-s)*mx+s*s*ex;y=(1-s)*(1-s)*at.y+2*s*(1-s)*my+s*s*ey;write(x,y,at.a*(1-s)-14*Math.sin(s*Math.PI),1-.88*s*s,s>.93?.2:1)}
  }else{
    var spin=Math.max(-90,Math.min(90,at.a*3+v.x*.06))||30;
    for(i=0;i<=n;i++){s=i/n*time/1000;write(at.x+v.x*s*.8,at.y+Math.max(-500,Math.min(900,v.y))*s+1300*s*s,at.a+spin*s,1,i<n*.6?1:1-(i/n-.6)/.4)}
  }
  return run(p.part,k,{duration:time,fill:"forwards"}).then(function(){p.all.remove();if(to)count()});
}
/* A tapped stub gives way at its holes first, from one side. One that was pulled is loose. The
   promise is kept as soon as it is off: then the answer may go out. */
function tear(t,b,value){
  if(calm())return Promise.resolve();
  var pulled=b.speed,p=copy(t,b),m=new DOMMatrix(getComputedStyle(b).transform),deck=t.closest(".disc-poster");
  var at={x:m.e,y:m.f,a:Math.atan2(m.b,m.a)*180/Math.PI};
  b.style.visibility="hidden";buzz(pulled?8:[6,40,10]);
  if(deck&&t.querySelector(".hp-sheet").checkVisibility({visibilityProperty:true}))leave(t,b,value,pulled?0:130);
  if(pulled){release(p,at,pulled,value==="yes");return Promise.resolve()}
  return run(p.part,[{transform:"none"},{transform:"rotate(2deg)",offset:.4},{transform:"rotate(10deg)"}],{duration:170,easing:"cubic-bezier(.5,0,.8,.6)",fill:"forwards"}).then(function(){release(p,{x:0,y:0,a:10},{x:30,y:-120},value==="yes")});
}
/* In Discover the rest of the sheet leaves the pile: yes up, maybe aside, no down. */
function leave(t,b,value,delay){
  var p=copy(t),torn=p.all.querySelector(".hp-stub[value="+value+"]");if(torn)torn.style.visibility="hidden";
  t.style.visibility="hidden";
  var out=value==="yes"?"translateY(-115vh) rotate(-3deg)":value==="maybe"?"translateX(115vw) rotate(9deg)":"translateY(110vh) rotate(-8deg)";
  run(p.all,[{transform:"none"},{transform:out}],{duration:460,delay:delay,easing:"cubic-bezier(.55,0,.85,.45)",fill:"both"}).then(function(){p.all.remove()});
}
/* The next sheet comes up from the pile, its print fades in. */
function arrive(t){
  if(!t||calm())return;
  run(t,[{transform:"translateY(9px) scale(.935)"},{transform:"none"}],{duration:560,easing:ease.spring});
  t.querySelectorAll(".hp-sheet>:not(.hp-motif),.hp-stubs").forEach(function(e){run(e,[{opacity:0},{opacity:1}],{duration:260,delay:90,fill:"backwards",easing:"ease-out"})});
  t.parentNode.querySelectorAll(".next").forEach(function(e,i){run(e,[{transform:"translateY(9px)",opacity:i?0:1},{transform:"none",opacity:1}],{duration:480,delay:60,fill:"backwards",easing:ease.settle})});
}
/* The answer is stamped on. A row that was swiped comes back from the side it went to. */
function stamp(n,side){
  if(!n||calm())return;
  if(side)run(n,[{transform:"translateX("+(side==="left"?-100:100)+"%)"},{transform:"none"}],{duration:460,easing:ease.settle});
  run(n.querySelector(".hp-gap b"),[{transform:"scale(1.7) rotate(-9deg)",opacity:0},{transform:"none",opacity:1}],{duration:420,delay:side?160:40,fill:"backwards",easing:ease.spring});
  run(n.querySelector(".hp-hang"),[{transform:"rotate(16deg)"},{transform:"rotate(7deg)"}],{duration:900,easing:ease.spring});
}

/* The same poster before and after: it moves to its new place, new ones come up. */
var PAPER=".hp-ticket[data-id],.hp-line[data-id]";
function key(e){return(e.dataset.size||"line")+e.dataset.id}
function here(all){var out=[];document.querySelectorAll(all).forEach(function(e){var r=e.getBoundingClientRect();if(inView(r))out.push({e:e,r:r})});return out}
function chosen(){
  var out={};document.querySelectorAll(".hp-togs:not(.wrap),.view").forEach(function(g){
    var c=g.querySelectorAll("[aria-current=true]"),name=g.getAttribute("aria-label");
    out[name]={left:g.scrollLeft,one:!g.querySelector(".dot"),at:c.length===1?c[0].getBoundingClientRect():null,on:Array.prototype.map.call(c,function(x){return x.textContent})}});
  return out;
}
function before(){var paper={};here("#main "+PAPER.replace(",",",#main ")).forEach(function(x){paper[key(x.e)]=x.r});return{paper:paper,chosen:chosen()}}
function slide(was){
  document.querySelectorAll(".hp-togs:not(.wrap),.view").forEach(function(g){
    var w=was[g.getAttribute("aria-label")];if(!w)return;g.scrollLeft=w.left;
    if(calm())return;
    g.querySelectorAll("[aria-current=true]").forEach(function(c){
      if(w.on.indexOf(c.textContent)>=0)return;
      var r=c.getBoundingClientRect(),from=getComputedStyle(g).color,o={duration:420,easing:ease.settle,pseudoElement:"::before"};
      if(w.one&&w.at)c.animate([{transform:"translateX("+(w.at.left-r.left)+"px) scaleX("+w.at.width/r.width+")",transformOrigin:"0 50%"},{transform:"none",transformOrigin:"0 50%"}],o);
      else{o.easing=ease.spring;c.animate([{transform:"scale(.6)",opacity:0},{transform:"none",opacity:1}],o)}
      c.animate([{color:from},{}],{duration:160});
    });
  });
}
function after(was){
  slide(was.chosen);if(calm()||!Object.keys(was.paper).length)return;
  var fresh=0;
  here("#main "+PAPER.replace(",",",#main ")).forEach(function(x){
    if(x.e.closest(".disc-poster"))return;
    var o=was.paper[key(x.e)],dx=o&&o.left-x.r.left,dy=o&&o.top-x.r.top;
    if(o){if(Math.abs(dx)+Math.abs(dy)>2)run(x.e,[{transform:"translate("+dx+"px,"+dy+"px)"},{transform:"none"}],{duration:480,easing:ease.settle})}
    else run(x.e,[{transform:"translateY(18px) scale(.97)",opacity:0},{transform:"none",opacity:1}],{duration:420,delay:Math.min(fresh++,8)*24,fill:"backwards",easing:ease.settle});
  });
}
/* A choice answers the finger at once, the content follows when it is there. */
function choose(a){
  var g=a.closest(".hp-togs:not(.wrap),.view"),was=g&&chosen()[g.getAttribute("aria-label")];
  if(!was||!was.one||!was.at||a.matches("[aria-current=true]"))return;
  g.querySelectorAll("[aria-current=true]").forEach(function(c){c.removeAttribute("aria-current")});a.setAttribute("aria-current","true");
  var w={};w[g.getAttribute("aria-label")]=was;slide(w);
}

/* From the wall to the page of an event, and back: its poster grows out of its place and returns
   to it. Browsers without view transitions between pages just change the page. */
function eventOf(url){var m=url&&/^\/event\/(\d+)$/.exec(new URL(url).pathname);return m&&m[1]}
function name(id){
  var all=here('.hp-ticket[data-id="'+id+'"],.hp-line[data-id="'+id+'"] .hp-line-when,.hp-slip[data-id="'+id+'"]').filter(function(x){return !x.e.closest(".bleed")});
  if(!all.length)return false;
  var own=document.querySelector(".bleed .hp-ticket");if(own)own.style.viewTransitionName="none";
  all[0].e.style.viewTransitionName="poster";return true;
}
addEventListener("pageswap",function(e){var id=e.viewTransition&&e.activation&&eventOf(e.activation.entry&&e.activation.entry.url);if(id)name(id)});
addEventListener("pagereveal",function(e){
  /* A page from the cache still has the name it left with. */
  document.querySelectorAll("[style*=view-transition-name]").forEach(function(x){x.style.viewTransitionName=""});
  if(!e.viewTransition)return;
  var a=window.navigation&&navigation.activation,from=a&&a.from&&eventOf(a.from.url),own=document.querySelector(".bleed .hp-ticket");
  if(own||from&&name(from)){if(e.viewTransition.types)e.viewTransition.types.add("open");
    if(!own)e.viewTransition.finished.then(function(){document.querySelectorAll("[style*=view-transition-name]").forEach(function(x){x.style.viewTransitionName=""})})}
});

/* A spring that starts with the speed of the finger. f gets the place, end is called at rest. */
function spring(from,to,speed,f,end){
  if(calm()){f(to);end();return}
  var x=from,v=speed,last=0;
  requestAnimationFrame(function step(t){
    var dt=Math.min(.032,last?(t-last)/1000:.016);last=t;
    for(var i=0;i<4;i++){v+=(-170*(x-to)-20*v)*dt/4;x+=v*dt/4}
    if(Math.abs(x-to)<.4&&Math.abs(v)<6){f(to);end()}else{f(x);requestAnimationFrame(step)}
  });
}
window.Motion={calm:calm,ease:ease,buzz:buzz,run:run,tear:tear,arrive:arrive,stamp:stamp,count:count,before:before,after:after,choose:choose,spring:spring};
})();
