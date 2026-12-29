/* Service worker: the app opens at once and shows the last state without a network.
   Pages come from the network first, so nobody sees old news while online. */
"use strict";
var FILES="files-@VERSION@",PAGES="pages-1",V="?v=@VERSION@";
var FIRST=["/offline","/static/happenings.css"+V,"/static/app.css"+V,"/static/happenings.js"+V,"/static/glass.js"+V,"/static/motion.js"+V,"/static/app.js"+V,"/static/early.js"+V,"/static/fonts/Bricolage-Narrow-latin.woff2","/static/fonts/Bricolage-Text-latin.woff2","/static/favicon.svg","/static/sand.svg"];
/* Only what somebody wants to look up on the way. Never pages with keys or links of others. */
function worthKeeping(path){return path==="/"||path==="/dabei"||path==="/orte"||/^\/(event|ort|kuenstler)\/[^/]+$/.test(path)}
/* Another person may sign in on this device. */
function changesPerson(path){return path==="/login"||/^\/(p|mail|beitreten)(\/|$)/.test(path)}

self.addEventListener("install",function(e){
  e.waitUntil(caches.open(FILES).then(function(c){return c.addAll(FIRST)}).then(function(){return self.skipWaiting()}));
});
self.addEventListener("activate",function(e){
  e.waitUntil(caches.keys().then(function(all){
    return Promise.all(all.filter(function(k){return k!==FILES&&k!==PAGES&&k!=="shared"}).map(function(k){return caches.delete(k)}));
  }).then(function(){return self.clients.claim()}));
});

function keep(request,response){
  var copy=response.clone();
  return caches.open(PAGES).then(function(c){
    return c.put(new URL(request.url).pathname,copy).then(function(){return c.keys()}).then(function(k){
      /* The oldest go first. */
      return Promise.all(k.slice(0,Math.max(0,k.length-60)).map(function(r){return c.delete(r)}));
    });
  });
}
/* The page cannot know that it is a copy, so it is told. */
function tell(id){
  return new Promise(function(ok){setTimeout(ok,600)}).then(function(){return self.clients.get(id)}).then(function(c){if(c)c.postMessage("copy")});
}
function page(request,path,event){
  return fetch(request).then(function(r){
    var plain=!new URL(request.url).search;
    if(r.ok&&!r.redirected&&plain&&worthKeeping(path))return keep(request,r).then(function(){return r},function(){return r});
    return r;
  }).catch(function(){
    return caches.open(PAGES).then(function(c){return c.match(path)}).then(function(r){if(r)event.waitUntil(tell(event.resultingClientId));return r||caches.match("/offline")});
  });
}
/* Something shared with the app. A picture waits here until the form takes it: the server
   would not accept a form that comes from another app. */
function shared(request){
  return request.formData().then(function(f){
    var word=function(k){var v=f.get(k);return typeof v==="string"?v.trim():""},file=f.get("bild");
    var words=[word("title"),word("text"),word("url")].filter(Boolean),all=words.join(" ");
    var q=new URLSearchParams({title:word("title"),text:word("text"),url:word("url")});
    if(file&&file.size)return caches.open("shared").then(function(c){
      return c.put("/geteilt",new Response(file,{headers:{"content-type":file.type,"x-name":encodeURIComponent(file.name||"bild")}}));
    }).then(function(){return Response.redirect("/neu?"+q+"#geteilt",303)});
    /* A website may be a venue, an event or both. The form for venues asks. */
    return Response.redirect((/https?:/.test(all)?"/orte/neu?":"/neu?")+q,303);
  });
}
/* Notifications. The server has sealed them, the browser has opened them (ADR 0060). */
self.addEventListener("push",function(e){
  var n={};try{n=e.data.json()}catch(x){}
  /* Every message has to be shown, or browsers take the permission away. */
  e.waitUntil(self.registration.showNotification(n.title||"happenings",{body:n.body||"Es gibt etwas Neues.",tag:n.tag||"news",renotify:true,lang:"de",
    icon:"/static/icons/any-192.png",badge:"/static/icons/mono-512.png",data:{path:n.path||"/"}}));
});
self.addEventListener("notificationclick",function(e){
  e.notification.close();
  var to=new URL(e.notification.data&&e.notification.data.path||"/",location.origin);
  if(to.origin!==location.origin)return;
  e.waitUntil(self.clients.matchAll({type:"window"}).then(function(all){
    var c=all[0];if(!c)return self.clients.openWindow(to.href);
    return c.focus().then(function(c){return c.navigate(to.href)}).catch(function(){return self.clients.openWindow(to.href)});
  }));
});
/* The push service gave this browser a new address. */
self.addEventListener("pushsubscriptionchange",function(e){
  var old=e.oldSubscription;if(!old)return;
  e.waitUntil((e.newSubscription?Promise.resolve(e.newSubscription):self.registration.pushManager.subscribe(old.options)).then(function(s){
    var said=s.toJSON();said.before=old.endpoint;
    return fetch("/mitteilungen/geraet",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(said)});
  }));
});
self.addEventListener("fetch",function(e){
  var u=new URL(e.request.url);
  if(e.request.method==="POST"&&u.origin===location.origin&&u.pathname==="/neu/geteilt"){e.respondWith(shared(e.request));return}
  if(e.request.method!=="GET"||u.origin!==location.origin)return;
  if(e.request.mode==="navigate"){
    if(changesPerson(u.pathname)){e.respondWith(caches.delete(PAGES).then(function(){return fetch(e.request)}));return}
    if(u.pathname.indexOf("/app/")===0){
      /* The installed app starts here and is sent on to the wall. */
      e.respondWith(fetch(e.request).catch(function(){return caches.open(PAGES).then(function(c){return c.match("/")}).then(function(r){return r||caches.match("/offline")})}));
      return;
    }
    e.respondWith(page(e.request,u.pathname,e));
  }else if(u.pathname.indexOf("/static/")===0||/\/zeichen\.png$/.test(u.pathname)){
    e.respondWith(caches.match(e.request).then(function(r){
      return r||fetch(e.request).then(function(n){
        if(n.ok){var copy=n.clone();caches.open(FILES).then(function(c){c.put(e.request,copy)})}
        return n;
      });
    }));
  }
});
