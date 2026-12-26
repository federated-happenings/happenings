/* Runs before the page is first painted, right after the column in the markup. The server sends
   the column without posters; drawn any later, it would flash on every page. */
(function(){
"use strict";
function kept(store,key){try{return window[store].getItem(key)}catch(e){return null}}
if(kept("localStorage","slim"))document.documentElement.dataset.side="slim";
window.Happenings.column(document.querySelector("#mark svg"),parseFloat(kept("sessionStorage","column"))||20);
})();
