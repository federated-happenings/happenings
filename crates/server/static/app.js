/* Page behaviour. Everything works without this file; it only makes it nicer:
   tearing, turning the column, filters without a jump, copying, waiting. */
(function(){
"use strict";
var H=window.Happenings,M=window.Motion,$=function(id){return document.getElementById(id)},timer;
function calm(){return matchMedia("(prefers-reduced-motion: reduce)").matches}
function memory(key,value){try{if(value===undefined)return sessionStorage.getItem(key);sessionStorage.setItem(key,value)}catch(e){return null}}

/* The column turns with the page and goes one poster further on every new page. */
var mark=document.querySelector("#mark svg"),base=parseFloat(memory("column"))||20,waiting=false;
function paint(){waiting=false;H.column(mark,base+(calm()?0:scrollY*.22))}
function step(){
  if(calm()){base+=60;paint();return}
  var from=base,start=0;
  requestAnimationFrame(function f(t){start=start||t;var p=Math.min(1,(t-start)/700);base=from+60*(1-Math.pow(1-p,3));paint();if(p<1)requestAnimationFrame(f)});
}
addEventListener("scroll",function(){if(!waiting){waiting=true;requestAnimationFrame(paint)}},{passive:true});
addEventListener("pagehide",function(){memory("column",(base+(calm()?0:scrollY*.22))%360)});
paint();if(memory("column"))step();

/* Day and night follow the device unless the person chose one. */
var night=matchMedia("(prefers-color-scheme: dark)"),root=document.documentElement;
function theme(){if(!/^(tag|nacht)$/.test(root.dataset.themeSetting))root.dataset.theme=night.matches?"nacht":"tag"}
theme();night.addEventListener("change",theme);

/* The side bar folds to its icons. This device remembers it; early.js reads it. */
var fold=$("fold");
function side(){var slim=root.dataset.side==="slim";fold.setAttribute("aria-expanded",!slim);fold.title=slim?"Leiste ausklappen":"Leiste einklappen"}
if(fold){fold.hidden=false;side();fold.onclick=function(){
  var slim=root.dataset.side!=="slim";
  if(slim)root.dataset.side="slim";else delete root.dataset.side;
  try{if(slim)localStorage.setItem("slim","1");else localStorage.removeItem("slim")}catch(e){}
  side();
}}

function toast(text,undo){
  clearTimeout(timer);var t=$("toast");t.textContent="";
  t.appendChild(document.createElement("span")).textContent=text;
  if(undo){var b=t.appendChild(document.createElement("button"));b.textContent="Rückgängig";b.onclick=function(){t.hidden=true;undo()}}
  if(t.hidden)M.run(t,[{transform:"translateY(14px)",opacity:0},{transform:"none",opacity:1}],{duration:M.QUICK,easing:M.SNAP});t.hidden=false;
  timer=setTimeout(function(){t.hidden=true},undo?9000:4000);
}

/* Answers: the server sends the same component in its new state. */
function send(id,size,value){
  return fetch("/event/"+id+"/antwort",{method:"POST",headers:{"X-Requested-With":"happenings"},body:new URLSearchParams({answer:value,size:size})})
    .then(function(r){if(!r.ok||r.redirected)throw r;return r.json()});
}
function element(html){var t=document.createElement("template");t.innerHTML=html.trim();return t.content.firstElementChild}
function going(n){var g=$("going");if(g)g.textContent=n||""}
H.wire(document,{tear:M.tear,answer:function(t,value){
  var id=t.dataset.id,size=t.dataset.size||"line",deck=t.closest("[data-next] .disc-poster,.disc-next");
  return send(id,size,value).then(function(r){
    going(r.going);
    var before=t.dataset.answer||"open",undo=function(){send(id,size,before).then(function(){swap(location.href)})};
    if(r.toast)toast(r.toast,undo);
    if(deck&&value!=="open")return swap("/entdecken").then(function(){history.replaceState(history.state,"","/entdecken");var n=document.querySelector("[data-next] .hp-ticket");M.arrive(n);return n});
    var n=element(r.html),side=t.classList.contains("hp-swipe")&&t.dataset.side;t.replaceWith(n);if(value!=="open")M.stamp(n,side);if(side&&value==="yes")M.count();
    /* The plan has a new gap, or one less. */
    if(document.querySelector("[data-plan]"))setTimeout(function(){swap(location.href)},900);return n;
  }).catch(function(e){var b=deck&&t.closest(".disc")&&document.querySelector(".disc-about");if(b)b.style.visibility="";toast("Das hat nicht geklappt. Bist du online?");throw e});
}});
H.pull(document);
H.swipe(document,function(){learnt("swipe")});

/* What the hand can do is said once, until the person has done it. */
var touch=matchMedia("(pointer:coarse)").matches;
function knows(what){try{return localStorage.getItem("knows-"+what)}catch(e){return 1}}
function learnt(what){try{localStorage.setItem("knows-"+what,1)}catch(e){}}
function tip(what,before,words){if(!touch||!before||knows(what)||document.querySelector("[data-tip="+what+"]"))return;var p=document.createElement("p");p.className="hint";p.dataset.tip=what;p.textContent=words;before.before(p)}
function tips(){
  var l=document.querySelector("main>.hp-dayset .hp-line button[value=yes]");tip("swipe",l&&l.closest(".hp-lines"),"Wisch eine Zeile nach rechts für Vielleicht, weiter für Ja, nach links für Nein.");
  if(narrow.matches)tip("turn",document.querySelector(".disc .flip"),"Tipp das Plakat an oder dreh es mit dem Finger um.");
  var d=document.querySelector(".disc");if(d)d.classList.add("turns");
  later();
}
var narrow=matchMedia("(max-width:759px)");

/* Discover on a phone: the poster turns with the finger. Past the edge the other side shows. */
function face(d,back){return back?d.querySelector(".disc-about"):d.querySelector(".hp-sheet")}
function tilt(d,from,angle){
  var over=Math.abs(angle)>90,back=from!==over;
  d.dataset.side=back?"back":"front";
  face(d,!back).style.transform="";
  face(d,back).style.transform=angle?"perspective(1100px) rotateY("+(over?angle-(angle<0?-180:180):angle)+"deg) scale("+(1-.05*Math.sin(Math.min(180,Math.abs(angle))*Math.PI/180))+")":"";
  /* Turned away from the light it is darker, and the light wanders over the glass. */
  if(window.Glass&&!back)Glass.turn(face(d,false),over?angle-(angle<0?-180:180):angle);
  face(d,!back).style.filter="";face(d,back).style.filter=angle?"brightness("+(1-.22*Math.sin(Math.min(180,Math.abs(angle))*Math.PI/180)).toFixed(3)+")":"";
}
function settle(d,from,angle,to,speed){
  var end=function(){
    tilt(d,from,to);[false,true].forEach(function(b){face(d,b).style.transform=face(d,b).style.filter=""});d.dataset.turning="";
    var back=d.dataset.side==="back",f=d.querySelector(".flip"),url="/entdecken"+(back?"?rueckseite="+d.dataset.id:"");
    f.href="/entdecken"+(back?"":"?rueckseite="+d.dataset.id);
    if(to){learnt("turn");history.replaceState(history.state,"",url)}
  };
  d.dataset.turning=1;
  M.glide(angle,to,speed||0,function(a){tilt(d,from,a)},end);
}
function turn(d,left){settle(d,d.dataset.side==="back",0,left?-180:180)}
(function(){
  var s=null,moved=0;
  document.addEventListener("pointerdown",function(e){
    var f=narrow.matches&&e.isPrimary&&!e.button&&!e.target.closest(".hp-line")&&e.target.closest(".disc .hp-sheet,.disc-about"),d=f&&f.closest(".disc");
    if(d&&!d.dataset.turning)s={d:d,x:e.clientX,y:e.clientY,id:e.pointerId,from:d.dataset.side==="back",at:e.timeStamp};
  });
  document.addEventListener("pointermove",function(e){
    if(!s||e.pointerId!==s.id)return;var dx=e.clientX-s.x;
    if(!s.on){if(Math.abs(dx)<10)return;if(Math.abs(e.clientY-s.y)>Math.abs(dx)){s=null;return}s.on=true;try{s.d.setPointerCapture(s.id)}catch(x){}}
    var a=Math.max(-180,Math.min(180,dx/s.d.offsetWidth*200)),dt=e.timeStamp-(s.t||s.at);if(dt>0)s.v=.6*(s.v||0)+.4*(a-(s.a||0))/dt*1000;s.t=e.timeStamp;
    if(Math.abs(a)>90!==Math.abs(s.a||0)>90)M.buzz(8);s.a=a;tilt(s.d,s.from,s.a);
  });
  function end(e){
    if(!s||e.pointerId!==s.id)return;var q=s;s=null;if(!q.on)return;moved=e.timeStamp;
    var quick=Math.abs(q.a)>20&&e.timeStamp-q.at<300;
    settle(q.d,q.from,q.a,e.type==="pointerup"&&(quick||Math.abs(q.a)>50)?(q.a<0?-180:180):0,e.timeStamp-q.t<80?Math.max(-900,Math.min(900,q.v||0)):0);
  }
  document.addEventListener("pointerup",end);document.addEventListener("pointercancel",end);
  document.addEventListener("dragstart",function(e){if(e.target.closest(".disc"))e.preventDefault()});
  /* A tap turns it as well. Links and buttons on the back stay what they are. */
  document.addEventListener("click",function(e){
    var d=e.target.closest(".disc");if(!d)return;
    if(e.timeStamp-moved<60){e.preventDefault();e.stopPropagation();return}
    var flip=e.target.closest(".flip");
    if(e.metaKey||e.ctrlKey||e.shiftKey||d.dataset.turning)return;
    if(flip||narrow.matches&&(e.target.closest(".hp-sheet")&&e.target.closest(".disc-poster")||e.target.closest(".disc-about")&&!e.target.closest("a,button,.row,.hp-line"))){e.preventDefault();e.stopPropagation();turn(d)}
  },true);
})();

/* The rest of a list comes by itself as soon as its end is near. */
var ahead=window.IntersectionObserver&&new IntersectionObserver(function(all){all.forEach(function(x){
  if(!x.isIntersecting)return;ahead.unobserve(x.target);
  var url=x.target.href;x.target.classList.add("wait");
  swap(url).then(function(){history.replaceState(history.state,"",url)}).catch(function(){x.target.classList.remove("wait")});
})},{rootMargin:"600px"});
function later(){var a=document.querySelector("a[data-more]");if(a&&ahead)ahead.observe(a)}

/* The calendar: the stack shows which days are in view and leads to them, and the place is
   kept over filters, answers and the way back. */
function days(){return Array.prototype.slice.call(document.querySelectorAll(".hp-day"))}
function shift(c,day){return day.getBoundingClientRect().left-c.getBoundingClientRect().left-(parseFloat(getComputedStyle(c).paddingLeft)||0)}
function place(){
  var c=$("kalender");if(!c)return "";
  var d=days().filter(function(d){return shift(c,d)+d.offsetWidth>1})[0];
  return d?d.id+"|"+Math.round(-shift(c,d)):"";
}
function go(to,smooth){
  var c=$("kalender"),p=to.split("|"),all=days();if(!c||!all.length)return;
  var d=all.filter(function(d){return d.id<=p[0]}).pop()||all[0];
  c.scrollTo({left:c.scrollLeft+shift(c,d)+(d.id===p[0]?+p[1]||0:0),behavior:smooth&&!calm()?"smooth":"instant"});
}
function seen(){
  var c=$("kalender");if(!c)return;
  var width=c.clientWidth,at={};
  days().forEach(function(d){var x=shift(c,d);if(x+d.offsetWidth/2>0&&x+d.offsetWidth/2<width)at["#"+d.id]=1});
  document.querySelectorAll(".hp-pile[data-day]").forEach(function(a){a.classList.toggle("seen",!!at[a.getAttribute("href")])});
}
function calendar(to){
  var c=$("kalender"),wait=false;if(!c)return;
  function fit(){c.style.setProperty("--top",Math.round(c.getBoundingClientRect().top+scrollY)+"px")}
  fit();if(document.fonts)document.fonts.ready.then(fit);
  c.addEventListener("scroll",function(){if(!wait){wait=true;requestAnimationFrame(function(){wait=false;seen()})}},{passive:true});
  if(to)go(to);seen();
}
addEventListener("resize",function(){var c=$("kalender");if(c){c.style.setProperty("--top",Math.round(c.getBoundingClientRect().top+scrollY)+"px");seen()}});
addEventListener("pagehide",function(){if($("kalender"))memory("day",place())});
(function(){
  var n=performance.getEntriesByType("navigation")[0];
  calendar(n&&n.type!=="navigate"?memory("day"):location.hash.slice(1));
})();

/* The heart: filled at once, sent on the side. The page stays as it is. */
function heart(f){
  var b=f.querySelector("button"),on=f.elements.on.value==="1",word=b.lastChild;
  var show=function(on){
    b.setAttribute("aria-pressed",on);f.elements.on.value=on?"0":"1";b.title=on?"Nicht mehr folgen":"Folgen";
    if(b.matches(".heart-tool")&&word.nodeType===3)word.textContent=on?"Gefolgt":"Folgen"};
  var body=new URLSearchParams({on:on?"1":"0"});show(on);M.buzz(on?10:5);
  M.run(b.querySelector("svg"),[{transform:on?"scale(1.35)":"scale(.8)"},{transform:"none"}],{duration:M.QUICK+40,easing:M.SNAP});
  f.sent=(f.sent||Promise.resolve()).then(function(){return fetch(f.action,{method:"POST",body:body})}).then(function(r){if(!r.ok||/^\/login/.test(new URL(r.url).pathname))throw r})
    .catch(function(){show(!on);toast("Das hat nicht geklappt. Bist du online?")});
}
document.addEventListener("submit",function(e){if(e.target.querySelector(".heart,.heart-tool")){e.preventDefault();heart(e.target)}});

/* How was it? Torn like any other stub, and the slip is gone. */
document.addEventListener("submit",function(e){
  var f=e.target,b=e.submitter;if(!f.matches(".hp-ask")||!b)return;
  e.preventDefault();if(f.dataset.busy)return;f.dataset.busy=1;
  var sent=fetch(f.action,{method:"POST",body:new URLSearchParams({value:b.value})}).then(function(r){if(!r.ok||/^\/login/.test(new URL(r.url).pathname))throw r});
  Promise.all([sent,M.tear(f,b,"no")]).then(function(){
    toast({gefallen:"Gemerkt. Davon mehr.",nicht:"Gemerkt. Davon weniger.","nicht-da":"Dann zählt es nicht."}[b.value]);
    return swap(location.href);
  }).catch(function(){swap(location.href).catch(function(){});toast("Das hat nicht geklappt. Bist du online?")});
});

/* Filters: exchange the content, keep the place. */
function swap(url,push){
  return fetch(url,{headers:{"X-Requested-With":"happenings"}}).then(function(r){if(!r.ok)throw r;return r.text()}).then(function(html){
    var next=new DOMParser().parseFromString(html,"text/html"),y=scrollY,day=place(),was=M.before(),reels={},menus=Array.prototype.map.call(document.querySelectorAll(".says[open]"),function(d){return d.dataset.says});
    document.querySelectorAll(".hp-reel").forEach(function(r){if(r.scrollLeft)reels[r.querySelector("h2").textContent]=r.scrollLeft});
    if(day)memory("day",day);
    $("main").innerHTML=next.getElementById("main").innerHTML;
    /* Several hints can be chosen in a row. */
    document.querySelectorAll(".says").forEach(function(d){d.open=menus.indexOf(d.dataset.says)>=0});
    document.querySelectorAll(".hp-reel").forEach(function(r){r.scrollLeft=reels[r.querySelector("h2").textContent]||0});
    var root=document.documentElement,lit=next.documentElement;if(!root.classList.contains("guest")){root.classList.toggle("lit",lit.classList.contains("lit"));root.setAttribute("style",lit.getAttribute("style")||"")}
    if(push){history.pushState({swap:1},"",url)}
    calendar(day||location.hash.slice(1)||(push?"":memory("day")));
    scrollTo(0,y);tips();M.after(was);
  });
}
addEventListener("popstate",function(){swap(location.href).catch(function(){location.reload()})});

document.addEventListener("click",function(e){
  var a=e.target.closest("a,button");if(!a)return;
  if(a.matches("a[data-day]")&&!e.metaKey&&!e.ctrlKey&&!e.shiftKey){e.preventDefault();go(a.hash.slice(1),true)}
  else if(a.matches("a[data-swap]")&&!e.metaKey&&!e.ctrlKey&&!e.shiftKey){
    e.preventDefault();M.choose(a);var label=a.getAttribute("aria-label")||a.textContent;
    swap(a.href,true).then(function(){
      Array.prototype.some.call(document.querySelectorAll("a[data-swap]"),function(x){if((x.getAttribute("aria-label")||x.textContent)===label&&x.getClientRects().length){x.focus({preventScroll:true});return true}});
    }).catch(function(){location.href=a.href});
  }else if(a.matches("[data-back]")&&history.length>1&&document.referrer.indexOf(location.origin)===0&&new URL(document.referrer).pathname!==location.pathname){e.preventDefault();history.back()}
  else if(a.dataset.copy){
    var url=a.dataset.copy;
    if("share"in a.dataset&&navigator.share){navigator.share({title:a.dataset.title,url:url}).catch(function(){});return}
    var done=function(){toast("Adresse kopiert")},show=function(){toast(url)};
    if(navigator.clipboard)navigator.clipboard.writeText(url).then(done,show);else show();
  }else if("picture"in a.dataset&&navigator.canShare){
    /* Phones hand the picture to other apps; everybody else downloads it. */
    var type={type:"image/png"};if(!navigator.canShare({files:[new File([""],"x.png",type)]}))return;
    e.preventDefault();a.classList.add("wait");
    fetch(a.href).then(function(r){if(!r.ok)throw r;return r.blob()}).then(function(b){
      a.classList.remove("wait");
      return navigator.share({files:[new File([b],a.download,type)]});
    }).catch(function(x){a.classList.remove("wait");if(!x||x.name!=="AbortError")location.href=a.href});
  }
});
document.addEventListener("submit",function(e){
  var b=e.submitter;if(!b||e.defaultPrevented)return;
  if(b.dataset.wait){setTimeout(function(){b.disabled=true;b.textContent=b.dataset.wait;b.classList.add("wait")})}
  /* An answer that leads back here must not lose the place. */
  if(e.target.method==="post")memory("scroll",location.pathname+location.search+"|"+scrollY);
});
var kept=memory("scroll");if(kept&&location.hash)memory("scroll","");else if(kept){memory("scroll","");kept=kept.split("|");if(kept[0]===location.pathname+location.search)scrollTo(0,+kept[1])}

/* Listen without leaving. The provider's player is loaded by this tap and never before; one at a time. */
var player=null;
function silence(back){
  if(!player)return;var key=player.key;removeEventListener("message",player.box.said);player.box.remove();player=null;
  document.querySelectorAll("[data-play][aria-current]").forEach(function(a){a.removeAttribute("aria-current")});
  if(back&&key.isConnected)key.focus({preventScroll:true});
}
function listen(key,other){
  var d=key.dataset,name=d.name,at=other?d.otherAt:d.at,page=other?d.otherPage:key.href,box=document.createElement("aside"),head=document.createElement("div"),frame=document.createElement("iframe");
  function add(tag,text){var x=head.appendChild(document.createElement(tag));x.textContent=text;return x}
  silence();key.setAttribute("aria-current","true");
  box.className="player";box.setAttribute("aria-label",name+" anhören");
  add("b",name);
  if(d.other){var turn=add("button",other?d.at:d.otherAt);turn.type="button";turn.setAttribute("aria-label","Lieber bei "+turn.textContent+" anhören");turn.onclick=function(){listen(key,!other);player.box.querySelector("button").focus({preventScroll:true})}}
  var out=add("a","Öffnen");out.href=page;out.target="_blank";out.rel="noopener noreferrer";out.setAttribute("aria-label","Bei "+at+" öffnen");out.onclick=function(){silence()};
  var shut=add("button","");shut.type="button";shut.className="shut";shut.setAttribute("aria-label","Player schließen");
  shut.innerHTML='<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="none" stroke="currentColor" stroke-width="3" d="M4 4L20 20M20 4L4 20"/></svg>';shut.onclick=function(){silence(true)};
  frame.title=at+"-Player: "+name;frame.allow="autoplay; encrypted-media; fullscreen; clipboard-write";frame.referrerPolicy="no-referrer";frame.src=other?d.other:d.play;
  /* Spotify has no word for this in the address, but takes it once it is ready. */
  box.said=function(e){if(e.source===frame.contentWindow&&e.origin==="https://open.spotify.com"&&e.data&&e.data.type==="ready")frame.contentWindow.postMessage({command:"play"},e.origin)};
  if(at==="Spotify")addEventListener("message",box.said);
  box.appendChild(head);box.appendChild(frame);document.body.appendChild(box);player={box:box,key:key};
  M.run(box,[{transform:"translateY(14px)",opacity:0},{transform:"none",opacity:1}],{duration:M.QUICK,easing:M.SNAP});
}
document.addEventListener("click",function(e){
  var key=e.target.closest("[data-play]");if(!key||e.metaKey||e.ctrlKey||e.shiftKey)return;
  e.preventDefault();if(player&&player.key===key)silence(true);else listen(key);
});
document.addEventListener("keydown",function(e){if(e.key==="Escape"&&player&&!document.querySelector(MENU))silence(true)});

tips();

/* A link into something folded opens it. */
function unfold(){var t=location.hash.length>1&&$(decodeURIComponent(location.hash.slice(1))),d=t&&t.closest("details:not([open])");if(d){d.open=true;d.scrollIntoView()}}
unfold();addEventListener("hashchange",unfold);

/* The choices of area and hints close like a menu. */
var MENU=".where[open],.says[open]";
document.addEventListener("click",function(e){document.querySelectorAll(MENU).forEach(function(d){if(!d.contains(e.target))d.open=false})});
document.addEventListener("keydown",function(e){var d=document.querySelector(MENU);if(d&&e.key==="Escape"){d.open=false;d.firstElementChild.focus()}});

/* What needs no button to confirm: sent as soon as it is changed. The page stays, only what
   depends on it (data-live) is exchanged, so nobody loses the field they are in. */
function dress(next){
  var from=next.documentElement;
  ["text","themeSetting"].forEach(function(k){root.dataset[k]=from.dataset[k]||""});
  if(from.dataset.theme)root.dataset.theme=from.dataset.theme;else theme();
  if(!root.classList.contains("guest")){root.classList.toggle("lit",from.classList.contains("lit"));root.setAttribute("style",from.getAttribute("style")||"")}
}
function keep(f){
  var body=new FormData(f);
  f.sent=(f.sent||Promise.resolve()).then(function(){return fetch(f.action,{method:"POST",body:new URLSearchParams(body)})}).then(function(r){
    return r.text().then(function(html){
      var next=new DOMParser().parseFromString(html,"text/html"),p=next.querySelector("main .lead");
      /* What was refused is not chosen; what somebody typed stays, so that they can correct it. */
      var ticks=Array.prototype.filter.call(f.elements,function(i){return /^(radio|checkbox)$/.test(i.type)});
      if(!r.ok){ticks.forEach(function(i){i.checked=i.defaultChecked});return toast(p?p.textContent:"Das hat nicht geklappt.")}
      if(/^\/login/.test(new URL(r.url).pathname)){location.reload();return}
      ticks.forEach(function(i){i.defaultChecked=new FormData(f).getAll(i.name).indexOf(i.value)>=0});dress(next);
      document.querySelectorAll("[data-live]").forEach(function(a){var b=next.getElementById(a.id);if(b&&b.innerHTML!==a.innerHTML)a.innerHTML=b.innerHTML});
      toast("Gespeichert");
    });
  }).catch(function(){toast("Das hat nicht geklappt. Bist du online?")});
}
document.querySelectorAll("[data-save]").forEach(function(b){b.hidden=true});
document.addEventListener("change",function(e){var f=e.target.form;if(f&&"auto"in f.dataset&&f.reportValidity())keep(f)});
/* The return key means the same as leaving the field. */
document.addEventListener("submit",function(e){if("auto"in e.target.dataset){e.preventDefault();if(document.activeElement)document.activeElement.blur()}});

/* A picture shared with the app waits in the service worker's store. */
(function(){
  var f=document.querySelector("[data-shared]");if(!f||location.hash!=="#geteilt"||!window.caches)return;
  caches.open("shared").then(function(c){return c.match("/geteilt").then(function(r){
    if(!r)return;
    return r.blob().then(function(b){
      var all=new DataTransfer();all.items.add(new File([b],decodeURIComponent(r.headers.get("x-name")||"bild"),{type:b.type}));
      f.files=all.files;history.replaceState(null,"",location.pathname+location.search);
      return c.delete("/geteilt");
    });
  })});
})();

/* A venue is being read: look now and then, and show everything once it is done. */
function busy(){var s=$("stand");return s&&s.querySelector("[data-reading]")}
function editing(){return Array.prototype.some.call(document.querySelectorAll("#main input:not([readonly])"),function(i){return i===document.activeElement||i.value!==i.defaultValue||i.checked!==i.defaultChecked})}
function watch(){
  if(!busy())return;
  setTimeout(function(){
    if(document.hidden)return watch();
    fetch(location.pathname,{headers:{"X-Requested-With":"happenings"}}).then(function(r){if(r.redirected||r.status===404)return null;if(!r.ok)throw r;return r.text()}).then(function(html){
      if(!html||!busy())return;
      var next=new DOMParser().parseFromString(html,"text/html"),done=!next.querySelector("[data-reading]");
      /* Name and colours may be new, so the whole page. Not while somebody types. */
      if(done&&!editing())return location.reload();
      ["stand","termine"].forEach(function(id){var a=$(id),b=next.getElementById(id);if(b&&a.innerHTML!==b.innerHTML)a.innerHTML=b.innerHTML});
      watch();
    }).catch(watch);
  },2500);
}
watch();
/* Jobs come and go for hours, so the list is only exchanged. */
function jobs(){
  var j=$("jobs");if(!j||!("live"in j.dataset))return;
  setTimeout(function(){
    if(document.hidden||j.contains(document.activeElement))return jobs();
    fetch(location.pathname+location.search,{headers:{"X-Requested-With":"happenings"}}).then(function(r){if(!r.ok||r.redirected)throw r;return r.text()}).then(function(html){
      var n=new DOMParser().parseFromString(html,"text/html").getElementById("jobs");
      if(!n)return;
      /* What somebody has unfolded stays so. */
      j.querySelectorAll("details[id]").forEach(function(d){var o=n.querySelector("#"+d.id);if(o)o.open=d.open});
      if(n.innerHTML!==j.innerHTML)j.replaceWith(document.adoptNode(n));
    }).catch(function(){}).then(jobs);
  },4000);
}
jobs();

/* The server measured the headline in the old typeface; the new one is wider or narrower. */
function voice(sample,face){
  var f=sample.querySelector(".hp-fit"),wide=function(){return parseFloat(getComputedStyle(sample).getPropertyValue("--cw"))},old=wide();
  sample.dataset.face=face;
  for(var n=1,k=wide()/old,w;n<=12;n++)if((w=f.style.getPropertyValue("--w"+n)))f.style.setProperty("--w"+n,w*k);
}
var typing;
document.addEventListener("input",function(e){
  var t=e.target;
  if(t.dataset.output)$(t.dataset.output).textContent=t.value;
  if("textPreview"in t.dataset)root.dataset.text=t.value;
  if(t.id==="q"){clearTimeout(typing);typing=setTimeout(function(){
    var url="/suche?q="+encodeURIComponent(t.value);
    fetch(url).then(function(r){return r.text()}).then(function(html){$("hits").innerHTML=new DOMParser().parseFromString(html,"text/html").getElementById("hits").innerHTML;history.replaceState(null,"",url)});
  },250)}
  if(t.name==="face"){var sample=document.querySelector("#look .hp-ticket");if(sample)voice(sample,t.value)}
  if(t.name==="mark"){var head=document.querySelector("#look .hp-head>span");if(head){head.className=t.value?"hp-mark":"";head.style.cssText=t.dataset.mark||"";head.textContent=t.dataset.name||""}}
  if(t.type==="color"){
    var f=t.form,s=document.querySelector("#look .hp-ticket"),p=f.elements.paper.value,i=f.elements.ink.value,r=H.contrast(p,i),used=H.ink(p,i);
    if(s){s.style.setProperty("--gp",p);s.style.setProperty("--gi",used)}
    $("contrast").textContent="Kontrast "+r.toFixed(1).replace(".",",")+" zu 1. "+(r>=4.5?"Gut lesbar.":"Zu schwach, die Schrift wird "+(used==="#000000"?"schwarz.":"weiß."));
  }
});

/* The installed app: offline copies, installing, and what to say about it. */
if("serviceWorker"in navigator)navigator.serviceWorker.register("/sw.js").catch(function(){});
function offline(){toast("Ohne Netz. Du siehst den letzten Stand")}
addEventListener("offline",offline);
if("serviceWorker"in navigator)navigator.serviceWorker.onmessage=function(e){if(e.data==="copy")offline()};
var asked,button=document.querySelector("[data-install]");
addEventListener("beforeinstallprompt",function(e){
  if(!button)return;e.preventDefault();asked=e;button.hidden=false;
  document.querySelectorAll("[data-app]").forEach(function(p){p.hidden=true});
});
if(button){
  button.onclick=function(){if(asked)asked.prompt().then(function(){button.hidden=true})};
  var apple=/iPhone|iPad|iPod/.test(navigator.userAgent)||(navigator.maxTouchPoints>1&&/Mac/.test(navigator.userAgent));
  var installed=navigator.standalone||matchMedia("(display-mode: standalone),(display-mode: window-controls-overlay)").matches;
  var hint=installed?"installed":apple?"ios":!isSecureContext?"insecure":/Mac/.test(navigator.userAgent)?"mac":"other";
  document.querySelector('[data-app="'+hint+'"]').hidden=false;
}
/* Passkeys: the browser asks the person, the server checks what comes back. */
function bytes(t){return Uint8Array.from(atob(t.replace(/-/g,"+").replace(/_/g,"/")),function(c){return c.charCodeAt(0)})}
function text(b){return btoa(String.fromCharCode.apply(null,new Uint8Array(b))).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/,"")}
function make(q){
  return navigator.credentials.create({publicKey:{challenge:bytes(q.challenge),rp:{id:q.rpId,name:q.place},user:{id:bytes(q.user),name:q.name,displayName:q.name},
    pubKeyCredParams:[{type:"public-key",alg:-7},{type:"public-key",alg:-257}],excludeCredentials:q.known.map(function(k){return{type:"public-key",id:bytes(k)}}),
    authenticatorSelection:{residentKey:"required",userVerification:"required"},attestation:"none",timeout:240000}}).then(function(c){
    var r=c.response,key=r.getPublicKey&&r.getPublicKey();if(!key)throw new Error("Dieser Browser ist dafür zu alt.");
    return{id:c.id,client:text(r.clientDataJSON),data:text(r.getAuthenticatorData()),key:text(key)}});
}
function show(q){
  return navigator.credentials.get({publicKey:{challenge:bytes(q.challenge),rpId:q.rpId,userVerification:"required",timeout:240000}}).then(function(c){
    var r=c.response;return{id:c.id,client:text(r.clientDataJSON),data:text(r.authenticatorData),signature:text(r.signature)}});
}
if(window.PublicKeyCredential)document.querySelectorAll("[data-passkey-box]").forEach(function(b){b.hidden=false}),document.querySelectorAll("[data-passkey-none]").forEach(function(b){b.hidden=true});
document.addEventListener("click",function(e){
  var b=e.target.closest("[data-passkey]");if(!b||b.disabled)return;
  var url="/passkey/"+b.dataset.passkey;b.disabled=true;
  fetch(url).then(function(r){if(!r.ok||r.redirected)throw new Error("Das hat nicht geklappt. Lade die Seite neu.");return r.json()}).then(b.dataset.passkey==="neu"?make:show)
    .then(function(said){return fetch(url,{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(said)})})
    .then(function(r){return r.json()}).then(function(r){if(!r.to)throw new Error(r.problem);if(r.to.split("#")[0]===location.pathname+location.search)location.reload();else location.href=r.to})
    .catch(function(x){b.disabled=false;
      if(x.name==="InvalidStateError")toast("Dieses Gerät hat schon einen Passkey für dein Konto.");
      else if(x.name!=="NotAllowedError"&&x.name!=="AbortError")toast(x.message)});
});

/* Notifications: the browser asks the person and names its address, the server keeps it. */
(function(){
  var box=document.querySelector("[data-push]");if(!box)return;
  var phone=/iPhone|iPad|iPod/.test(navigator.userAgent)||(navigator.maxTouchPoints>1&&/Mac/.test(navigator.userAgent));
  function is(what){box.querySelectorAll("[data-push-is]").forEach(function(p){p.hidden=p.dataset.pushIs!==what})}
  function row(s){return crypto.subtle.digest("SHA-256",new TextEncoder().encode(s.endpoint)).then(function(d){
    return document.querySelector('[data-device="'+Array.prototype.map.call(new Uint8Array(d),function(b){return("0"+b.toString(16)).slice(-2)}).join("")+'"]')})}
  if(!isSecureContext)return is("insecure");
  if(!("serviceWorker"in navigator&&"PushManager"in window&&"Notification"in window))return is(phone&&!navigator.standalone?"ios":"none");
  if(Notification.permission==="denied")return is("denied");
  var ready=navigator.serviceWorker.ready;
  /* Whoever was signed out elsewhere, or somebody else on this device, is not known any more. */
  ready.then(function(r){return r.pushManager.getSubscription()}).then(function(s){return s&&row(s)}).then(function(r){
    is(r?"on":"off");if(r)r.querySelector("small").textContent="Dieses Gerät";
  }).catch(function(){is("off")});
  function reload(){location.replace("/mitteilungen")}
  function off(){return ready.then(function(r){return r.pushManager.getSubscription()}).then(function(s){return s&&s.unsubscribe()})}
  box.querySelector("[data-push-on]").onclick=function(){
    var b=this;b.disabled=true;b.classList.add("wait");
    Notification.requestPermission().then(function(p){
      if(p==="denied"){is("denied");throw null}
      if(p!=="granted")throw null;
      /* An old address may belong to another key or another person. */
      return off().then(function(){return ready}).then(function(r){return r.pushManager.subscribe({userVisibleOnly:true,applicationServerKey:bytes(box.dataset.push)})});
    }).then(function(s){return fetch("/mitteilungen/geraet",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(s)})})
      .then(function(r){if(r.redirected)throw new Error("Lade die Seite neu und melde dich an.");return r.json()}).then(function(r){if(r.problem)throw new Error(r.problem);reload()})
      .catch(function(x){b.disabled=false;b.classList.remove("wait");if(x)toast(x.name==="AbortError"?"Der Browser erreicht seinen Mitteilungsdienst nicht.":x.message)});
  };
  box.querySelector("[data-push-off]").onclick=function(){
    var f;ready.then(function(r){return r.pushManager.getSubscription()}).then(function(s){return s&&row(s)}).then(function(r){f=r&&r.querySelector("form");return off()}).then(function(){if(f)f.submit();else reload()});
  };
})();
})();
/* The strip of Szene begins with the page that is open. */
(function(){var on=document.querySelector(".strip-list>.sections [aria-current]");if(on)on.parentNode.scrollLeft=on.offsetLeft-on.parentNode.clientWidth/2+on.offsetWidth/2})();
