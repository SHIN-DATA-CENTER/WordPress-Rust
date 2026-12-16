// Server-rendered controls work without JavaScript. Do not replace sources,
// fetch artwork, or start the first item on the visitor's behalf.
'use strict';
for (const group of document.querySelectorAll('figure.wp-block-playlist.wpr-playlist')) {
  const tracks = [...group.querySelectorAll('li.wp-block-playlist-track > :is(audio,video)[controls]')]
    .filter(media => media.closest('figure') === group);
  if (!tracks.length || tracks.length > 64) continue;
  let active;
  tracks.forEach((media,index) => {
    media.addEventListener('play',()=>{
      active=media;
      for (const other of tracks) {
        if (other !== media && !other.paused) other.pause();
        other.parentElement.classList.toggle('wpr-track-active',other === media);
      }
    });
    media.addEventListener('ended',()=>{
      if (active !== media || !media.ended) return;
      active=undefined;
      media.parentElement.classList.remove('wpr-track-active');
      const next=tracks[index+1];
      if (!next || document.hidden || next.closest('details:not([open])') || next.closest('[hidden]')) return;
      // Let a blocked play or an unsupported codec leave the native control
      // available; never skip ahead or refetch a rejected track.
      next.play().catch(()=>{});
    });
  });
}
