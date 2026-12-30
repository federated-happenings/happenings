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
var PANES=".hp-own:not([data-maybe])>a,.hp-ticket .hp-sheet,.hp-ticket .hp-stub,.hp-line-when,.sign>div,.show-sheet,.show .hp-stub",RAYS=16,POINTS=48;
var VERTEX="#version 300 es\nin vec2 a;void main(){gl_Position=vec4(a,0.,1.);}";
var FRAGMENT=`#version 300 es
precision highp float;
uniform vec2 size,origin,pane;      /* of this part, its place in the pane, the whole pane; in CSS px */
uniform float scale,dark,clear,turn,cracked,loose;
uniform vec3 base,ink,second;       /* linear light */
uniform vec4 open;                  /* which edges are cut free: top, right, bottom, left */
uniform vec3 holes;                 /* 1 below, 2 above; pitch; phase */
uniform float radius;
uniform vec2 crack[${POINTS}];uniform int points;
uniform sampler2D shapes;           /* red: shades of the ink, green: shapes in the second colour */
uniform int layer;                  /* 0 the pane, 1 its light on the wall, 2 what it reflects */
uniform vec2 corner,place,sun;             /* where it is drawn; place of the pane, seen from the middle of the window; tilt of the light */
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
float contrast;
/* What is left of white light behind the pane. */
vec3 through(vec2 q,float nz){
  vec2 uv=q/pane;
  /* How far light travels through the dye. Always to the side on which the print stays readable. */
  float wave=noise(q/90.+3.)*.6+noise(q/38.+9.)*.25+length(uv-vec2(.85,.1))*.35;
  float li=dot(ink,vec3(.2126,.7152,.0722)),lb=dot(base,vec3(.2126,.7152,.0722));
  contrast=(max(li,lb)+.05)/(min(li,lb)+.05);
  float way=1.+(dark>.5?mix(-.10,.42,smoothstep(6.,11.,contrast))*wave-.05*clear:.08-.05*smoothstep(5.,8.,contrast)+.24*wave+.08*clear);
  way/=max(.72,nz);
  float side=clamp(dot(uv-.5,vec2(.42,.9))*1.15+.5+.22*(noise(q/120.+20.)-.5),0.,1.);
  vec3 dye=mix(mix(log(beside(base,.52)),log(max(base,.0015)),smoothstep(0.,.5,side)),log(beside(base,-.60)),smoothstep(.5,1.,side));
  return exp(dye*way);
}
const float REACH=18.;
/* The sun stands in front of the wall. Its light goes through the pane and falls on the wall in the
   colour of the glass; the sun is a disc, so the edge is soft. */
vec4 wall(vec2 p){
  vec2 h=pane*.5,e=abs(p-h)-h+10.;float d=-(length(max(e,0.))+min(max(e.x,e.y),0.)-10.);
  vec3 t=through(clamp(p,vec2(0),pane),1.);t+=sqrt(t)*.22*(1.-t)*exp(-abs(d-3.)/7.);
  float a=smoothstep(-13.,9.,d)*.55;
  vec3 s=mix(t*12.92,1.055*pow(t,vec3(1./2.4))-.055,step(.0031308,t));return vec4(s*a,a);}
/* The sun on the rough surface: a broad matt glow (GGX), seen from in front of the window, and a
   glint on the edges that are turned to it. */
vec4 sheen(vec2 p){
  through(p,1.);vec3 v=normalize(vec3(-(place+p),560.)),l=normalize(vec3(-.2+sun.x,-.4+sun.y,1.)),m=normalize(l+v);
  float a2=.012,g=m.z*m.z*(a2-1.)+1.,glow=a2*a2/(g*g);
  vec2 e=min(p,pane-p);float d=min(e.x,e.y);vec2 out_=e.x<e.y?vec2(sign(p.x-pane.x*.5),0):vec2(0,sign(p.y-pane.y*.5));
  float glint=(1.-smoothstep(.3,1.9,d))*pow(max(dot(out_,normalize(l.xy)),0.),2.)*.5;
  float most=dark>.5?.15:mix(.05,.14,smoothstep(5.,9.,contrast));
  float a=glow*most*(.86+.28*noise(p*2.1))+glint;a+=(hash(p+.5)-.5)/255.;a=clamp(a,0.,1.);return vec4(a);}
void main(){
  vec2 at=gl_FragCoord.xy-corner,p=vec2(at.x,size.y*scale-at.y)/scale;
  if(layer==1){color=wall(p-REACH);return;}
  if(layer==2){color=sheen(p);return;}
  vec2 q=p+origin,uv=q/pane;
  float line,under,d=cut(p,line,under);
  if(loose>.5&&under<0.){color=vec4(0);return;}
  vec2 lean=vec2(dFdx(d),-dFdy(d));lean/=max(length(lean),.001);
  float bevel=1.-smoothstep(0.,2.2,d);
  /* The blasted surface. */
  float h0=noise(q*2.3)+.5*noise(q*5.1),hx=noise((q+vec2(.35,0))*2.3)+.5*noise((q+vec2(.35,0))*5.1),hy=noise((q+vec2(0,.35))*2.3)+.5*noise((q+vec2(0,.35))*5.1);
  vec2 rough=vec2(hx-h0,hy-h0);
  vec3 n=normalize(vec3(-rough*.3-lean*bevel*1.1,1.));
  vec3 light=through(q,n.z);
  /* What lies behind, seen through a rough surface. */
  float depth=min(40.,pane.x*.12),spin=6.2831853*hash(gl_FragCoord.xy),jitter=hash(gl_FragCoord.yx+7.);vec2 seen=vec2(0);
  for(int i=0;i<${RAYS};i++){float u=(float(i)+jitter)/${RAYS}.,a=spin+float(i)*2.3999632,t=atan(.36*sqrt(u/(1.001-u)));
    vec2 o=vec2(cos(a),sin(a))*tan(t*.34)*depth-n.xy*4.;seen+=textureLod(shapes,(q+o)/pane,1.).rg;}
  seen/=${RAYS}.;float shade=seen.x*mix(.7,.88,smoothstep(5.,8.,contrast));
  light=mix(light,ink,dark>.5?1.-pow(1.-shade,2.2):pow(shade,2.2)*1.5);
  /* The second colour was chosen so that the ink can be read on it, so it is never mixed with ink. */
  light=mix(light,second,seen.y);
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
  ["size","origin","pane","scale","dark","clear","turn","cracked","loose","base","ink","second","open","holes","radius","crack","points","shapes","layer","corner","place","sun"].forEach(function(n){at[n]=gl.getUniformLocation(program,n)});
  gl.bindBuffer(gl.ARRAY_BUFFER,gl.createBuffer());gl.bufferData(gl.ARRAY_BUFFER,new Float32Array([-1,-1,3,-1,-1,3]),gl.STATIC_DRAW);
  var a=gl.getAttribLocation(program,"a");gl.enableVertexAttribArray(a);gl.vertexAttribPointer(a,2,gl.FLOAT,false,0,0);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL,true);gl.bindTexture(gl.TEXTURE_2D,gl.createTexture());gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR_MIPMAP_LINEAR);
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
      motif.setTransform(m);motif.globalAlpha=o;motif.fillStyle=motif.strokeStyle=e.closest("[data-second]")?"#0f0":"#f00";if(fill!=="none")motif.fill(path,e.getAttribute("fill-rule")||"nonzero");if(width){motif.lineWidth=width;motif.stroke(path)}
    });
  }
  gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,drawing);gl.generateMipmap(gl.TEXTURE_2D);
}
/* A stub that is pointed at or taken is filled with the ink of its poster, all three alike. Orange
   is the answer: only a Yes that is taken gets it. */
var mouse=matchMedia("(hover:hover)");
function mine(e){return e.matches(".hp-stub[value=yes]:is(:active,.hp-pull,.hp-torn),.hp-stub[aria-pressed=true]")}
function filled(e){return e.matches(".hp-stub:not(.hp-hang):is(:active,.hp-pull,.hp-torn)")||mouse.matches&&e.matches(".hp-stub:not(.hp-hang):hover")}
function measure(e){
  var host=e.closest(".hp-ticket,.show,.sign,.hp-line,.hp-own"),w=e.offsetWidth,h=e.offsetHeight;
  if(!host||!w||!h||e.closest("[data-answer=no],.show.done"))return null;
  var css=getComputedStyle(host),stub=e.classList.contains("hp-stub"),row=e.classList.contains("hp-line-when"),whole=host.matches(".hp-ticket,.show"),
    m={e:e,w:w,h:h,x:0,y:0,W:w,H:h,base:css.getPropertyValue("--g"),ink:css.getPropertyValue("--gk"),svg:host.querySelector(".hp-motif"),open:[1,row?0:1,1,1],holes:[0,10,0],clear:stub?1:0,radius:4,small:row};
  if(whole){
    m.W=host.offsetWidth;m.H=host.offsetHeight;
    var pitch=m.W/Math.round(m.W/10),form=e.closest("form");
    if(stub){m.x=e.offsetLeft+(form.offsetParent===e.offsetParent?0:form.offsetLeft);if(form.contains(e.offsetParent))m.x=form.offsetLeft+e.offsetLeft;m.y=m.H-h;m.open=[e.classList.contains("hp-hang")?1:0,1,1,1];m.holes=[2,pitch,-m.x]}
    else if(e.nextElementSibling){m.open=[1,1,0,1];m.holes=[1,pitch,0]}
  }
  if(e.matches(".hp-own>a"))m.holes=[2,m.W/Math.round(m.W/10),0];
  var own=mine(e);
  if(own||filled(e)){var ink=m.ink;m.ink=own?css.getPropertyValue("--on-tear"):m.base;m.base=own?css.getPropertyValue("--tear"):ink;m.svg=null;m.clear=0;m.x=-m.w*.25;m.y=-m.h*.25;m.W=m.w*1.5;m.H=m.h*1.5}
  return m;
}
function paint(m){
  if(!m||!start())return;
  var e=m.e,k=kept.get(e)||{},c=k.canvas,z=Math.min(2,window.devicePixelRatio||1),w=Math.round(m.w*z),h=Math.round(m.h*z);
  if(!c||c.parentNode!==e){c=e.querySelector(":scope>canvas.glass")||document.createElement("canvas");c.className="glass";c.setAttribute("aria-hidden","true");k.canvas=c;kept.set(e,k);e.prepend(c)}
  if(c.width!==w||c.height!==h){c.width=w;c.height=h}
  if(surface.width<w||surface.height<h){surface.width=Math.max(surface.width,w);surface.height=Math.max(surface.height,h)}
  var base=rgb(m.base),ink=rgb(m.ink),lum=function(c){return.2126*c[0]+.7152*c[1]+.0722*c[2]},cr=k.crack,second=m.svg&&m.svg.querySelector("[data-second]"),pts=new Float32Array(POINTS*2);
  shapes(m.svg,m.W,m.H);
  if(cr)cr.points.slice(0,POINTS).forEach(function(p,i){pts[2*i]=p[0];pts[2*i+1]=p[1]});
  gl.uniform1i(at.layer,0);gl.uniform2f(at.corner,0,0);gl.viewport(0,0,w,h);gl.uniform2f(at.size,m.w,m.h);gl.uniform2f(at.origin,m.x,m.y);gl.uniform2f(at.pane,m.W,m.H);gl.uniform1f(at.scale,z);
  gl.uniform3fv(at.base,base);gl.uniform3fv(at.ink,ink);gl.uniform3fv(at.second,second?rgb(second.getAttribute("fill")):base);gl.uniform1f(at.dark,lum(ink)<lum(base)?1:0);gl.uniform1f(at.clear,m.clear);gl.uniform1f(at.turn,k.turn||0);
  gl.uniform4fv(at.open,m.open);gl.uniform3fv(at.holes,m.holes);gl.uniform1f(at.radius,m.radius);
  gl.uniform2fv(at.crack,pts);gl.uniform1i(at.points,cr?Math.min(POINTS,cr.points.length):0);gl.uniform1f(at.cracked,cr?cr.open:0);gl.uniform1f(at.loose,cr&&cr.loose?1:0);
  gl.drawArrays(gl.TRIANGLES,0,3);
  var x=c.getContext("2d");x.globalCompositeOperation="copy";x.drawImage(surface,0,surface.height-h,w,h,0,0,w,h);
  k.w=m.w;k.h=m.h;if(!e.classList.contains("gpu"))e.classList.add("gpu");
  if(!e.classList.contains("hp-stub")&&!e.classList.contains("hp-line-when"))sunlight(m,base,ink,lum(ink)<lum(base)?1:0);
}
/* Two more layers for a sheet or a sign: below it the light it lets through, above it what it
   reflects. Only the second is computed again when the light moves. */
var REACH=18,lit=new Map(),light={x:0,y:0},due=false;
function layer(host,name,first){var c=host.querySelector(":scope>canvas."+name);if(!c){c=document.createElement("canvas");c.className=name;c.setAttribute("aria-hidden","true");if(first)host.prepend(c);else host.append(c)}return c}
function room(w,h){if(surface.width<w||surface.height<h){surface.width=Math.max(surface.width,w);surface.height=Math.max(surface.height,h)}}
function draw(o,w,h,W,H,n,x,y){
  gl.viewport(x,y,W,H);gl.uniform1i(at.layer,n);gl.uniform2f(at.corner,x,y);gl.uniform2f(at.size,w,h);gl.uniform2f(at.pane,o.W,o.H);gl.uniform1f(at.scale,.5);gl.uniform1f(at.clear,0);
  gl.uniform3fv(at.base,o.base);gl.uniform3fv(at.ink,o.ink);gl.uniform1f(at.dark,o.dark);gl.drawArrays(gl.TRIANGLES,0,3);
}
function take(c,W,H,x,y){if(c.width!==W||c.height!==H){c.width=W;c.height=H}var t=c.getContext("2d");t.globalCompositeOperation="copy";t.drawImage(surface,x,surface.height-y-H,W,H,0,0,W,H)}
function sunlight(m,base,ink,dark){
  var host=m.e.parentNode,whole=host.querySelector(".hp-stub:not(.hp-hang)"),o={W:m.w,H:whole?m.H:m.h,base:base,ink:ink,dark:dark,x:m.e.offsetLeft,y:m.e.offsetTop};
  if(m.e.offsetParent!==host)o.x=o.y=0;
  o.cast=layer(host,"cast",true);o.sheen=layer(host,"sheen");
  o.cast.style.cssText="left:"+(o.x-REACH)+"px;top:"+(o.y-REACH)+"px;width:"+(o.W+2*REACH)+"px;height:"+(o.H+2*REACH)+"px";
  o.sheen.style.cssText="left:"+o.x+"px;top:"+o.y+"px;width:"+o.W+"px;height:"+o.H+"px";
  var w=o.W+2*REACH,h=o.H+2*REACH,W=Math.round(w/2),H=Math.round(h/2);
  room(W,H);draw(o,w,h,W,H,1,0,0);take(o.cast,W,H,0,0);lit.set(host,o);host.classList.add("sun");shine([[host,o]]);
}
/* All reflections of a frame are drawn side by side first and then taken in one go. */
function shine(all){
  var x=0,y=0,row=0,wide=Math.max(surface.width,400),seen=[];
  all.forEach(function(a){
    var o=a[1],r=a[0].getBoundingClientRect();if(!r.width||r.bottom<-40||r.top>innerHeight+40)return;
    var W=Math.round(o.W/2),H=Math.round(o.H/2);if(x&&x+W>wide){x=0;y+=row;row=0}
    seen.push({o:o,W:W,H:H,x:x,y:y,left:r.left+o.x-innerWidth/2,top:r.top+o.y-innerHeight/2});x+=W;row=Math.max(row,H);wide=Math.max(wide,W);
  });
  if(!seen.length)return;room(wide,y+row);gl.uniform2f(at.sun,light.x,light.y);
  seen.forEach(function(q){gl.uniform2f(at.place,q.left,q.top);draw(q.o,q.o.W,q.o.H,q.W,q.H,2,q.x,q.y)});
  seen.forEach(function(q){take(q.o.sheen,q.W,q.H,q.x,q.y)});
}
/* Scrolling moves the panes under the light, the mouse moves the light. */
function shift(){if(due||broken||!lit.size)return;due=true;requestAnimationFrame(function(){due=false;if(broken)return;var all=[];lit.forEach(function(o,host){if(host.isConnected)all.push([host,o]);else lit.delete(host)});shine(all)})}
var still=matchMedia("(prefers-reduced-motion: reduce)");
function toward(x,y,k){
  if(still.matches||Math.abs(x-light.x)+Math.abs(y-light.y)<.02)return;light.x+=(x-light.x)*k;light.y+=(y-light.y)*k;shift();
}
addEventListener("scroll",function(){if(!still.matches)shift()},{passive:true,capture:true});
if(matchMedia("(hover:hover) and (pointer:fine)").matches)addEventListener("pointermove",function(e){toward((e.clientX/innerWidth-.5)*.34,(e.clientY/innerHeight-.5)*.34,.12)},{passive:true});
function drop(e){
  var o=lit.get(e.parentNode);if(o&&!e.classList.contains("hp-stub")){o.cast.remove();o.sheen.remove();lit.delete(e.parentNode);e.parentNode.classList.remove("sun")}
  var k=kept.get(e);if(k&&k.canvas)k.canvas.remove();kept.delete(e);e.classList.remove("gpu")}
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
  var a=from.querySelectorAll("canvas"),b=to.querySelectorAll("canvas");
  b.forEach(function(c,i){if(a[i]&&a[i].width)c.getContext("2d").drawImage(a[i],0,0)});
}
/* The pane is held against the light at another angle, in degrees. */
function turn(e,angle){var k=e&&kept.get(e);if(!k||!k.canvas)return;k.turn=Math.sin(angle*Math.PI/180);paint(measure(e))}
/* A crack in the upper edge of a stub: its points, how far it has come, and if the piece is off. */
function crack(e,points,open,loose){
  var k=kept.get(e);if(!k||!k.canvas||broken)return false;
  k.crack=points&&{points:points,open:open,loose:loose};paint(measure(e));return true;
}
function press(ev){var b=ev.target.closest&&ev.target.closest(".hp-stub");if(b&&kept.has(b)&&!b.closest("[data-busy]"))requestAnimationFrame(function(){if(kept.has(b)&&b.isConnected)paint(measure(b))})}
["pointerdown","pointerup","pointercancel","pointerover","pointerout"].forEach(function(n){addEventListener(n,press,true)});
function begin(){
  if(!document.body)return;fill(document.body);
  if(!begin.on){begin.on=true;new MutationObserver(function(all){all.forEach(function(m){m.addedNodes.forEach(function(n){if(n.nodeType===1&&n.tagName!=="CANVAS")fill(n)})})}).observe(document.body,{childList:true,subtree:true})}
}
addEventListener("pagereveal",begin);document.addEventListener("DOMContentLoaded",begin);
matchMedia("(prefers-color-scheme:dark)").addEventListener("change",again);
window.Glass={copy:copy,turn:turn,crack:crack,repaint:function(e){if(kept.has(e))paint(measure(e))}};
})();
