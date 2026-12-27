/* Glass: every sheet is a pane of dyed, sandblasted glass, computed for each pixel on the graphics
   card (WebGL 2, which unlike WebGPU also works without https in the own network).
   Dye: Beer-Lambert, colour to the power of the way light takes through the pane. Blur: every
   pixel sends sixteen rays through a rough surface (GGX) to the shapes behind it; the grain is
   what is left of that chance. Edges, holes and breaks: distance fields that bend the surface
   towards the light. See DESIGN.md, Shape and space.
   One context paints all panes, each once, and the page keeps the picture. So scrolling costs
   nothing. Without a graphics card the page keeps the look from app.css. */
(function(){
"use strict";
var PANES=".hp-ticket .hp-sheet,.hp-ticket .hp-stub,.hp-line-when,.sign>div,.show-sheet,.show .hp-stub",RAYS=16,POINTS=48;
var VERTEX="#version 300 es\nin vec2 a;void main(){gl_Position=vec4(a,0.,1.);}";
var FRAGMENT=`#version 300 es
precision highp float;
uniform vec2 size,origin,pane;      /* of this part, its place in the pane, the whole pane; in CSS px */
uniform float scale,dark,clear,turn,cracked,loose;
uniform vec3 base,ink;              /* linear light */
uniform vec4 open;                  /* which edges are cut free: top, right, bottom, left */
uniform vec3 holes;                 /* 1 below, 2 above; pitch; phase */
uniform float radius;
uniform vec2 crack[${POINTS}];uniform int points;
uniform sampler2D shapes;
out vec4 color;
const float PI=3.14159265;
float hash(vec2 p){vec3 q=fract(vec3(p.xyx)*.1031);q+=dot(q,q.yzx+33.33);return fract((q.x+q.y)*q.z);}
float noise(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);
  return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+vec2(1,1)),f.x),f.y);}
vec3 toLab(vec3 c){vec3 l=pow(max(mat3(.4122214708,.2119034982,.0883024619,.5363325363,.6806995451,.2817188376,.0514459929,.1073969566,.6299787005)*c,0.),vec3(1./3.));
  return mat3(.2104542553,1.9779984951,.0259040371,.7936177850,-2.4285922050,.7827717662,-.0040720468,.4505937099,-.8086757660)*l;}
vec3 fromLab(vec3 c){vec3 l=mat3(1.,1.,1.,.3963377774,-.1055613458,-.0894841775,.2158037573,-.0638541728,-1.2914855480)*c;l=l*l*l;
  return mat3(4.0767416621,-1.2684380046,-.0041960863,-3.3077115913,2.6097574011,-.7034186147,.2309699292,-.3413193965,1.7076147010)*l;}
/* A dye next to this one: same lightness, other hue. */
vec3 beside(vec3 c,float a){vec3 l=toLab(c);float s=sin(a),k=cos(a);return clamp(fromLab(vec3(l.x,k*l.y-s*l.z,s*l.y+k*l.z)),.0015,1.);}
float segment(vec2 p,vec2 a,vec2 b){vec2 d=b-a;return length(p-a-d*clamp(dot(p-a,d)/dot(d,d),0.,1.));}
/* Distance to the nearest cut: edge, hole or break. */
float cut(vec2 p,out float line,out float under){
  vec4 e=mix(vec4(1e3),vec4(p.y,size.x-p.x,size.y-p.y,p.x),open);
  float d=min(min(e.x,e.y),min(e.z,e.w));
  vec2 c=vec2(radius)-vec2(min(e.w,e.y),min(e.x,e.z));if(c.x>0.&&c.y>0.)d=radius-length(c);
  if(holes.x>0.){float y=holes.x<1.5?size.y-.5:.5,x=mod(p.x-holes.z,holes.y)-holes.y*.5;d=min(d,length(vec2(x,p.y-y))-3.);}
  line=1e3;under=1.;
  for(int i=1;i<points;i++){vec2 a=crack[i-1],b=crack[i];if(a.x<=cracked*size.x)line=min(line,segment(p,a,b));
    if(p.x>=a.x&&p.x<=b.x)under=p.y-mix(a.y,b.y,(p.x-a.x)/max(b.x-a.x,.001));}
  if(loose>.5)d=min(d,line);
  return d;}
void main(){
  vec2 p=vec2(gl_FragCoord.x,size.y*scale-gl_FragCoord.y)/scale,q=p+origin,uv=q/pane;
  float line,under,d=cut(p,line,under);
  if(loose>.5&&under<0.){color=vec4(0);return;}
  vec2 lean=vec2(dFdx(d),-dFdy(d));lean/=max(length(lean),.001);
  float bevel=1.-smoothstep(0.,2.2,d);
  /* The blasted surface. */
  float h0=noise(q*2.3)+.5*noise(q*5.1),hx=noise((q+vec2(.35,0))*2.3)+.5*noise((q+vec2(.35,0))*5.1),hy=noise((q+vec2(0,.35))*2.3)+.5*noise((q+vec2(0,.35))*5.1);
  vec2 rough=vec2(hx-h0,hy-h0);
  vec3 n=normalize(vec3(-rough*.3-lean*bevel*1.1,1.));
  /* How far light travels through the dye. Always to the side on which the print stays readable. */
  float wave=noise(q/90.+3.)*.6+noise(q/38.+9.)*.25+length(uv-vec2(.85,.1))*.35;
  float li=dot(ink,vec3(.2126,.7152,.0722)),lb=dot(base,vec3(.2126,.7152,.0722)),contrast=(max(li,lb)+.05)/(min(li,lb)+.05);
  float way=1.+(dark>.5?mix(-.10,.42,smoothstep(6.,11.,contrast))*wave-.05*clear:.08-.05*smoothstep(5.,8.,contrast)+.24*wave+.08*clear);
  way/=max(.72,n.z);
  float side=clamp(dot(uv-.5,vec2(.42,.9))*1.15+.5+.22*(noise(q/120.+20.)-.5),0.,1.);
  vec3 dye=mix(mix(log(beside(base,.52)),log(max(base,.0015)),smoothstep(0.,.5,side)),log(beside(base,-.60)),smoothstep(.5,1.,side));
  vec3 light=exp(dye*way);
  /* What lies behind, seen through a rough surface. */
  float depth=min(84.,pane.x*.24),spin=6.2831853*hash(gl_FragCoord.xy),jitter=hash(gl_FragCoord.yx+7.),seen=0.;
  for(int i=0;i<${RAYS};i++){float u=(float(i)+jitter)/${RAYS}.,a=spin+float(i)*2.3999632,t=atan(.36*sqrt(u/(1.001-u)));
    vec2 o=vec2(cos(a),sin(a))*tan(t*.34)*depth-n.xy*4.;seen+=textureLod(shapes,(q+o)/pane,2.).a;}
  seen*=mix(.7,.88,smoothstep(5.,8.,contrast))/${RAYS}.;
  light=mix(light,ink,dark>.5?1.-pow(1.-seen,2.2):pow(seen,2.2)*1.5);
  /* The print throws some of its colour into the pane. */
  light+=ink*(1.-dark)*.04*max(0.,1.-10.*length(toLab(base).yz))*exp(-2.6*length((uv-vec2(.95,.05))*vec2(1.,.8)));
  /* Light from the upper left; it moves when the pane is turned. */
  vec3 l=normalize(vec3(-.5+turn*1.6,-.8,.75)),half_=normalize(l+vec3(0,0,1));
  float nl=max(dot(n,l),0.),nh=max(dot(n,half_),0.),a2=.09,g=nh*nh*(a2-1.)+1.,shine=a2/(PI*g*g)*(.04+.96*pow(1.-max(half_.z,0.),5.));
  light*=1.+.26*dot(rough,l.xy);
  light+=shine*nl*(.22+bevel*1.6)*(dark>.5?1.:.55);
  /* Light that is caught in the pane comes out where it is cut. */
  light+=(sqrt(light)*.30+.05)*exp(-max(d,0.)/1.3);
  if(points>0&&loose<.5&&line<2.5){float k=1.-smoothstep(.45,1.1,line);light=mix(light*(1.-.45*smoothstep(2.5,.6,line)),vec3(1.),k);}
  float alpha=mix(contrast>7.?mix(.965,.84,loose):mix(.985,.93,loose),1.,bevel);
  light=clamp(light,0.,1.);
  vec3 s=mix(light*12.92,1.055*pow(light,vec3(1./2.4))-.055,step(.0031308,light));
  color=vec4(s*alpha,alpha);
}`;
var gl,surface,at,kept=new WeakMap(),broken=false,pen=document.createElement("canvas").getContext("2d"),drawing=document.createElement("canvas"),motif=drawing.getContext("2d",{willReadFrequently:true}),drawn=null;
function start(){
  if(gl||broken)return gl;
  surface=document.createElement("canvas");
  /* A software renderer would be slower than the look from the style sheet. */
  gl=surface.getContext("webgl2",{alpha:true,premultipliedAlpha:true,antialias:false,depth:false,failIfMajorPerformanceCaveat:true});
  var info=gl&&gl.getExtension("WEBGL_debug_renderer_info");
  if(!gl||info&&/swiftshader|llvmpipe|softpipe|software|basic render/i.test(gl.getParameter(info.UNMASKED_RENDERER_WEBGL))){broken=true;gl=null;return null}
  var program=gl.createProgram();
  [[gl.VERTEX_SHADER,VERTEX],[gl.FRAGMENT_SHADER,FRAGMENT]].forEach(function(s){var x=gl.createShader(s[0]);gl.shaderSource(x,s[1]);gl.compileShader(x);if(!gl.getShaderParameter(x,gl.COMPILE_STATUS))console.warn("glass",gl.getShaderInfoLog(x));gl.attachShader(program,x)});
  gl.linkProgram(program);if(!gl.getProgramParameter(program,gl.LINK_STATUS)){broken=true;gl=null;return null}
  gl.useProgram(program);at={};
  ["size","origin","pane","scale","dark","clear","turn","cracked","loose","base","ink","open","holes","radius","crack","points","shapes"].forEach(function(n){at[n]=gl.getUniformLocation(program,n)});
  gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array([-1,-1,3,-1,-1,3]),gl.STATIC_DRAW);
  var a=gl.getAttribLocation(program,"a");gl.enableVertexAttribArray(a);gl.vertexAttribPointer(a,2,gl.FLOAT,false,0,0);
  gl.bindTexture(gl.TEXTURE_2D,gl.createTexture());gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR_MIPMAP_LINEAR);
  gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
  /* The card was taken away: back to the look from the style sheet. */
  surface.addEventListener("webglcontextlost",function(){broken=true;gl=null;document.querySelectorAll(".gpu").forEach(drop)});
  return gl;
}
function rgb(c){
  pen.fillStyle="#000";pen.fillStyle=c;var h=pen.fillStyle;if(h.charAt(0)!=="#")return[0,0,0];
  return[1,3,5].map(function(i){var v=parseInt(h.substr(i,2),16)/255;return v<=.04045?v/12.92:Math.pow((v+.055)/1.055,2.4)});
}
/* The shapes of a poster as a texture. They come as a small picture of simple parts, so they can
   be drawn at once, without waiting for an image to load. */
function shapes(svg,w,h){
  if(drawn&&drawn.svg===svg&&drawn.w===w&&drawn.h===h)return;drawn={svg:svg,w:w,h:h};
  drawing.width=256;drawing.height=Math.max(8,Math.min(512,Math.round(256*h/w)));
  if(svg){
    var v=svg.viewBox.baseVal,k=Math.max(w/v.width,h/v.height),r=drawing.width/w,s=drawing.height/h,x=(w-v.width*k)/2,y=(h-v.height*k)/2;
    svg.querySelectorAll("path,ellipse,circle,rect").forEach(function(e){
      var m=new DOMMatrix([k*r,0,0,k*s,x*r,y*s]),up=[],p,o=1,fill,width=0;
      for(p=e;p&&p!==svg;p=p.parentNode){up.unshift(p);if(p.hasAttribute("opacity"))o*=+p.getAttribute("opacity")}
      up.forEach(function(p){var t=p.transform.baseVal.consolidate();if(t){var a=t.matrix;m=m.multiply(new DOMMatrix([a.a,a.b,a.c,a.d,a.e,a.f]))}
        if(p.hasAttribute("fill"))fill=p.getAttribute("fill");if(p.hasAttribute("stroke-width"))width=+p.getAttribute("stroke-width")});
      var path,g=function(n){return+e.getAttribute(n)||0};
      if(e.tagName==="path")path=new Path2D(e.getAttribute("d"));else{path=new Path2D();if(e.tagName==="rect")path.rect(g("x"),g("y"),g("width"),g("height"));else path.ellipse(g("cx"),g("cy"),g("rx")||g("r"),g("ry")||g("r"),0,0,7)}
      motif.setTransform(m);motif.globalAlpha=o;if(fill!=="none")motif.fill(path,e.getAttribute("fill-rule")||"nonzero");if(width){motif.lineWidth=width;motif.stroke(path)}
    });
  }
  gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,drawing);gl.generateMipmap(gl.TEXTURE_2D);
}
/* Orange is the answer: the pane of the Yes changes its dye while it is taken. */
var mouse=matchMedia("(hover:hover)");
function mine(e){return e.matches(".hp-stub[value=yes]:is(:active,.hp-pull,.hp-torn),.hp-stub[aria-pressed=true]")||mouse.matches&&e.matches(".hp-stub[value=yes]:hover")}
function measure(e){
  var host=e.closest(".hp-ticket,.show,.sign,.hp-line"),w=e.offsetWidth,h=e.offsetHeight;
  if(!host||!w||!h||e.closest("[data-answer=no],.show.done"))return null;
  var css=getComputedStyle(host),stub=e.classList.contains("hp-stub"),row=e.classList.contains("hp-line-when"),whole=host.matches(".hp-ticket,.show"),
    m={e:e,w:w,h:h,x:0,y:0,W:w,H:h,base:css.getPropertyValue("--g"),ink:css.getPropertyValue("--gk"),svg:host.querySelector(".hp-motif"),open:[1,row?0:1,1,1],holes:[0,10,0],clear:stub?1:0,radius:4,small:row};
  if(whole){
    m.W=host.offsetWidth;m.H=host.offsetHeight;
    var pitch=m.W/Math.round(m.W/10),form=e.closest("form");
    if(stub){m.x=e.offsetLeft+(form.offsetParent===e.offsetParent?0:form.offsetLeft);if(form.contains(e.offsetParent))m.x=form.offsetLeft+e.offsetLeft;m.y=m.H-h;m.open=[e.classList.contains("hp-hang")?1:0,1,1,1];m.holes=[2,pitch,-m.x]}
    else if(e.nextElementSibling){m.open=[1,1,0,1];m.holes=[1,pitch,0]}
  }
  if(mine(e)){m.base=css.getPropertyValue("--tear");m.ink=css.getPropertyValue("--on-tear");m.svg=null;m.clear=0;m.x=-m.w*.25;m.y=-m.h*.25;m.W=m.w*1.5;m.H=m.h*1.5}
  return m;
}
function paint(m){
  if(!m||!start())return;
  var e=m.e,k=kept.get(e)||{},c=k.canvas,z=Math.min(2,window.devicePixelRatio||1),w=Math.round(m.w*z),h=Math.round(m.h*z);
  if(!c||c.parentNode!==e){c=e.querySelector(":scope>canvas.glass")||document.createElement("canvas");c.className="glass";c.setAttribute("aria-hidden","true");k.canvas=c;kept.set(e,k);e.prepend(c)}
  if(c.width!==w||c.height!==h){c.width=w;c.height=h}
  if(surface.width<w||surface.height<h){surface.width=Math.max(surface.width,w);surface.height=Math.max(surface.height,h)}
  var base=rgb(m.base),ink=rgb(m.ink),lum=function(c){return.2126*c[0]+.7152*c[1]+.0722*c[2]},cr=k.crack,pts=new Float32Array(POINTS*2);
  shapes(m.svg,m.W,m.H);
  if(cr)cr.points.slice(0,POINTS).forEach(function(p,i){pts[2*i]=p[0];pts[2*i+1]=p[1]});
  gl.viewport(0,0,w,h);gl.uniform2f(at.size,m.w,m.h);gl.uniform2f(at.origin,m.x,m.y);gl.uniform2f(at.pane,m.W,m.H);gl.uniform1f(at.scale,z);
  gl.uniform3fv(at.base,base);gl.uniform3fv(at.ink,ink);gl.uniform1f(at.dark,lum(ink)<lum(base)?1:0);gl.uniform1f(at.clear,m.clear);gl.uniform1f(at.turn,k.turn||0);
  gl.uniform4fv(at.open,m.open);gl.uniform3fv(at.holes,m.holes);gl.uniform1f(at.radius,m.radius);
  gl.uniform2fv(at.crack,pts);gl.uniform1i(at.points,cr?Math.min(POINTS,cr.points.length):0);gl.uniform1f(at.cracked,cr?cr.open:0);gl.uniform1f(at.loose,cr&&cr.loose?1:0);
  gl.drawArrays(gl.TRIANGLES,0,3);
  var x=c.getContext("2d");x.globalCompositeOperation="copy";x.drawImage(surface,0,surface.height-h,w,h,0,0,w,h);
  k.w=m.w;k.h=m.h;if(!e.classList.contains("gpu"))e.classList.add("gpu");
}
function drop(e){var k=kept.get(e);if(k&&k.canvas)k.canvas.remove();kept.delete(e);e.classList.remove("gpu")}
/* Only what is near the window has a picture. It is there before it can be seen. */
var NEAR=900,near=new IntersectionObserver(function(all){
  if(broken)return;var on=[];
  all.forEach(function(x){if(!x.isIntersecting)drop(x.target);else if(!kept.has(x.target))on.push(x.target)});on.map(measure).forEach(paint);
},{rootMargin:NEAR+"px"}),grown=new ResizeObserver(function(all){
  all.map(function(x){var k=kept.get(x.target);return k&&k.canvas&&(x.target.offsetWidth!==k.w||x.target.offsetHeight!==k.h)?measure(x.target):null}).forEach(paint)}),seen=new WeakSet();
function fill(root){
  if(broken||!root.querySelectorAll)return;
  var all=Array.prototype.slice.call(root.querySelectorAll(PANES));if(root.matches&&root.matches(PANES))all.push(root);
  all=all.filter(function(e){return!seen.has(e)&&!e.closest(".hp-loose-paper")});if(!all.length||!start())return;
  var now=all.filter(function(e){seen.add(e);var r=e.getBoundingClientRect();return r.width&&r.top<innerHeight*1.2&&r.bottom>-100});
  now.map(measure).forEach(paint);all.forEach(function(e){near.observe(e);grown.observe(e)});
}
function again(){document.querySelectorAll(".gpu").forEach(function(e){paint(measure(e))})}
/* A copy of an element has empty pictures: they are carried over. */
function copy(from,to){
  var a=from.querySelectorAll("canvas.glass"),b=to.querySelectorAll("canvas.glass");
  b.forEach(function(c,i){if(a[i]&&a[i].width)c.getContext("2d").drawImage(a[i],0,0)});
}
/* The pane is held against the light at another angle, in degrees. */
function turn(e,angle){var k=e&&kept.get(e);if(!k||!k.canvas)return;k.turn=Math.sin(angle*Math.PI/180);paint(measure(e))}
/* A crack in the upper edge of a stub: its points, how far it has come, and if the piece is off. */
function crack(e,points,open,loose){
  var k=kept.get(e);if(!k||!k.canvas||broken)return false;
  k.crack=points&&{points:points,open:open,loose:loose};paint(measure(e));return true;
}
function press(ev){var b=ev.target.closest&&ev.target.closest(".hp-stub[value=yes]");if(b&&kept.has(b)&&!b.closest("[data-busy]"))requestAnimationFrame(function(){if(kept.has(b)&&b.isConnected)paint(measure(b))})}
["pointerdown","pointerup","pointercancel","pointerover","pointerout"].forEach(function(n){addEventListener(n,press,true)});
function begin(){
  if(!document.body)return;fill(document.body);
  if(!begin.on){begin.on=true;new MutationObserver(function(all){all.forEach(function(m){m.addedNodes.forEach(function(n){if(n.nodeType===1&&n.tagName!=="CANVAS")fill(n)})})}).observe(document.body,{childList:true,subtree:true})}
}
addEventListener("pagereveal",begin);document.addEventListener("DOMContentLoaded",begin);
matchMedia("(prefers-color-scheme:dark)").addEventListener("change",again);
window.Glass={copy:copy,turn:turn,crack:crack,repaint:function(e){if(kept.has(e))paint(measure(e))}};
})();
