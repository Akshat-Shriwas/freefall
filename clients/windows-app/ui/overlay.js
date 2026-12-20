"use strict";
const { listen } = window.__TAURI__.event;
const buddy = document.getElementById("buddy");
const note = document.getElementById("note");
let hideBuddy, hideNote;

listen("companion-point", ({ payload: p }) => {
  buddy.classList.remove("gone", "land");
  buddy.style.transform = `translate(${p.x}px, ${p.y}px)`;
  clearTimeout(hideBuddy);
  // The ripple marks where it arrives (after the glide), not where it left.
  setTimeout(() => { buddy.classList.remove("land"); void buddy.offsetWidth; buddy.classList.add("land"); }, 520);
  hideBuddy = setTimeout(() => buddy.classList.add("gone"), 5000);
});

listen("companion-note", ({ payload: text }) => {
  note.textContent = String(text);
  note.classList.remove("gone");
  clearTimeout(hideNote);
  hideNote = setTimeout(() => note.classList.add("gone"), 4000);
});

// A soft glow on the pill follows how loud the person is.
listen("mic-level", ({ payload: p }) => note.style.setProperty("--lvl", Math.min(1, p * 3)));
