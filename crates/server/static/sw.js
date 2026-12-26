/* Service worker: the app opens at once and shows the last state without a network.
   Pages come from the network first, so nobody sees old news while online. */
"use strict";
var FILES="files-@VERSION@",PAGES="pages-1",V="?v=@VERSION@";
var FIRST=["/offline","/static/happenings.css"+V,"/static/app.css"+V,"/static/happenings.js"+V,"/static/app.js"+V,"/static/early.js"+V,"/static/fonts/Bricolage-Narrow-latin.woff2","/static/fonts/Bricolage-Text-latin.woff2","/static/favicon.svg"];
/* Only what somebody wants to look up on the way. Never pages with keys or links of others. */
function worthKeeping(path){return path==="/"||path==="/dabei"||path==="/orte"||/^\/(event|ort|kuenstler)\/[^/]+$/.test(path)}
/* Another person may sign in on this device. */
function changesPerson(path){return path==="/login"||/^\/(p|mail|beitreten)(\/|$)/.test(path)}

self.addEventListener("install",function(e){
  e.waitUntil(caches.open(FILES).then(function(c){return c.addAll(FIRST)}).then(function(){return self.skipWaiting()}));
});
self.addEventListener("activate",function(e){
  e.waitUntil(caches.keys().then(function(all){
    return Promise.all(all.filter(function(k){return k!==FILES&&k!==PAGES}).map(function(k){return caches.delete(k)}));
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
self.addEventListener("fetch",function(e){
  var u=new URL(e.request.url);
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
