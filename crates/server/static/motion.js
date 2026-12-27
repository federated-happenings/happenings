/* Motion: between hand and screen. Paper has weight, so what a finger throws keeps its speed and
   falls; what the page does itself is off at once and stops firmly. Card, not rubber: nothing
   swings past its place. See DESIGN.md, Motion.
   Nothing waits for a movement: copies of the paper fly, the page below has moved on already.
   With reduced motion none of this runs. */
(function(){
"use strict";
function calm(){return matchMedia("(prefers-reduced-motion: reduce)").matches||!Element.prototype.animate}
/* The same as --snap, --quick and --move in happenings.css. */
var SNAP="cubic-bezier(.2,.7,.3,1)",QUICK=120,MOVE=240;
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
  g.style.cssText+=";z-index:50;left:"+r.left+"px;top:"+r.top+"px;width:"+r.width+"px;height:"+r.height+"px";
  document.body.appendChild(g);
  return{all:g,part:c};
}
/* Where answers are collected: the entry "Dabei". */
function home(){var g=document.getElementById("going"),s=g&&g.parentNode.querySelector("svg"),r=s&&s.getBoundingClientRect();return r&&inView(r)?r:null}
function count(){var g=document.getElementById("going"),s=g&&g.parentNode.querySelector("svg");run(s,[{transform:"translateY(4px)"},{transform:"none"}],{duration:QUICK,easing:SNAP})}

/* Off it goes: a yes flies to "Dabei", everything else drops with the speed it had. */
function release(p,at,v,yes){
  var r=p.part.getBoundingClientRect(),to=yes&&home(),k=[],n=18,time=to?340:460,i,s,x,y;
  var write=function(x,y,a,z,o){k.push({transform:"translate("+x.toFixed(1)+"px,"+y.toFixed(1)+"px) rotate("+a.toFixed(1)+"deg) scale("+z.toFixed(3)+")",opacity:o})};
  if(to){
    var ex=at.x+to.left+to.width/2-(r.left+r.width/2)+r.width*.44,ey=at.y+to.top+to.height/2-(r.top+r.height/2)+r.height*.44;
    /* On in the direction of the throw, and faster and faster towards the target. */
    var mx=(at.x+ex)/2+Math.max(-90,Math.min(90,v.x*.1)),my=at.y+(ey-at.y)*.35;
    for(i=0;i<=n;i++){s=i/n;s=.45*s+.55*s*s;x=(1-s)*(1-s)*at.x+2*s*(1-s)*mx+s*s*ex;y=(1-s)*(1-s)*at.y+2*s*(1-s)*my+s*s*ey;write(x,y,at.a+s*14,1-.88*s*s,1)}
  }else{
    var spin=Math.max(-90,Math.min(90,at.a*3+v.x*.06))||30;
    for(i=0;i<=n;i++){s=i/n*time/1000;write(at.x+v.x*s*.8,at.y+Math.max(-500,Math.min(900,v.y))*s+2300*s*s,at.a+spin*s,1,i<n*.6?1:1-(i/n-.6)/.4)}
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
  if(deck)leave(t,value,pulled?0:90);
  if(pulled){release(p,at,pulled,value==="yes");return Promise.resolve()}
  /* Hole by hole. */
  return run(p.part,[{transform:"none",easing:"steps(4)"},{transform:"rotate(10deg)"}],{duration:QUICK,fill:"forwards"}).then(function(){release(p,{x:0,y:0,a:10},{x:60,y:0},value==="yes")});
}
/* In Discover the rest of the sheet leaves the pile, whichever side is up: yes up, maybe aside,
   no down. */
function leave(t,value,delay){
  var d=t.closest(".disc"),back=d.querySelector(".disc-about"),r=t.getBoundingClientRect(),q=back.getBoundingClientRect(),over=d.dataset.side==="back"&&getComputedStyle(back).position==="absolute";
  var p=copy(t),torn=p.all.querySelector(".hp-stub[value="+value+"]");if(torn)torn.style.visibility="hidden";
  if(over){
    var c=back.cloneNode(true);c.style.cssText+=";inset:auto;left:"+(q.left-r.left)+"px;top:"+(q.top-r.top)+"px;width:"+q.width+"px;height:"+q.height+"px";
    p.all.querySelector(".hp-sheet").style.visibility="hidden";p.all.appendChild(c);c.scrollTop=back.scrollTop;back.style.visibility="hidden";
  }
  t.style.visibility="hidden";
  var out=value==="yes"?"translateY(-115vh) rotate(-2deg)":value==="maybe"?"translateX(115vw) rotate(5deg)":"translateY(110vh) rotate(-5deg)";
  run(p.all,[{transform:"none"},{transform:out}],{duration:300,delay:delay,easing:"cubic-bezier(.5,0,.9,.6)",fill:"both"}).then(function(){p.all.remove()});
}
/* The next sheet moves up by the thickness of the pile and is printed at once. */
function arrive(t){
  if(!t||calm())return;
  run(t,[{transform:"translateY(9px)"},{transform:"none"}],{duration:QUICK,easing:SNAP});
  t.parentNode.querySelectorAll(".next").forEach(function(e){run(e,[{transform:"translateY(9px)"},{transform:"none"}],{duration:QUICK,easing:SNAP})});
}
/* The answer is stamped on. A row that was swiped comes back from the side it went to. */
function stamp(n,side){
  if(!n||calm())return;
  if(side)run(n,[{transform:"translateX("+(side==="left"?-100:100)+"%)"},{transform:"none"}],{duration:200,easing:SNAP});
  run(n.querySelector(".hp-gap b"),[{transform:"scale(1.4)",opacity:0},{transform:"scale(1.3)",opacity:1,offset:.3},{transform:"none",opacity:1}],{duration:QUICK,delay:side?120:0,fill:"backwards",easing:"ease-in"});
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
var sliding={};
function slide(was){
  document.querySelectorAll(".hp-togs:not(.wrap),.view").forEach(function(g){
    var name=g.getAttribute("aria-label"),w=was[name],now=performance.now(),k=sliding[name],gone=0;if(!w)return;g.scrollLeft=w.left;
    if(calm())return;
    /* The content came while the filling was on its way: it goes on where it was. */
    if(k&&now-k.since<QUICK+40){w=k.was;gone=now-k.since}
    var ink=getComputedStyle(g).color,dark=getComputedStyle(g.querySelector("[aria-current=true]")||g).color,turn=function(e,a,b){e.animate([{color:a},{color:b}],{duration:QUICK*.6}).currentTime=gone};
    g.querySelectorAll(".hp-tog").forEach(function(c){
      var on=c.matches("[aria-current=true]"),had=w.on.indexOf(c.textContent)>=0;if(on===had)return;
      if(!on){if(w.one)turn(c,dark,ink);return}
      if(!gone)sliding[name]={since:now,was:w};
      var r=c.getBoundingClientRect(),o={duration:QUICK+40,easing:SNAP,pseudoElement:"::before"};
      (w.one&&w.at?c.animate([{transform:"translateX("+(w.at.left-r.left)+"px) scaleX("+w.at.width/r.width+")",transformOrigin:"0 50%"},{transform:"none",transformOrigin:"0 50%"}],o)
        :c.animate([{transform:"scale(.85)",opacity:0},{transform:"none",opacity:1}],o)).currentTime=gone;
      turn(c,ink,dark);
    });
  });
}
function after(was){
  slide(was.chosen);if(calm()||!Object.keys(was.paper).length)return;
  var fresh=0;
  here("#main "+PAPER.replace(",",",#main ")).forEach(function(x){
    if(x.e.closest(".disc-poster"))return;
    var o=was.paper[key(x.e)],dx=o&&o.left-x.r.left,dy=o&&o.top-x.r.top;
    if(o){if(Math.abs(dx)+Math.abs(dy)>2)run(x.e,[{transform:"translate("+dx+"px,"+dy+"px)"},{transform:"none"}],{duration:MOVE,easing:SNAP})}
    else run(x.e,[{transform:"translateY(10px)",opacity:0},{transform:"none",opacity:1}],{duration:QUICK+20,delay:Math.min(fresh++,6)*14,fill:"backwards",easing:SNAP});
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

/* Goes on with the speed of the finger and stops without swinging. f gets the place, end is
   called at rest. */
function glide(from,to,speed,f,end){
  if(calm()){f(to);end();return}
  var x=from,v=speed,last=0;
  requestAnimationFrame(function step(t){
    var dt=Math.min(.032,last?(t-last)/1000:.016);last=t;
    for(var i=0;i<4;i++){v+=(-520*(x-to)-46*v)*dt/4;x+=v*dt/4}
    if(Math.abs(x-to)<.4&&Math.abs(v)<6){f(to);end()}else{f(x);requestAnimationFrame(step)}
  });
}
window.Motion={calm:calm,SNAP:SNAP,QUICK:QUICK,buzz:buzz,run:run,tear:tear,arrive:arrive,stamp:stamp,count:count,before:before,after:after,choose:choose,glide:glide};
})();
