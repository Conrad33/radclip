// The page's entry point. Each part of the page is a module in ui/ that wires up its own elements
// when imported; this file imports them in order and draws the first state. Pure logic (no DOM) lives
// in lib/ and is unit tested in test/.
import { startupMark } from './ui/startup.js';
import './ui/errors.js';
import { initPlayer } from './ui/player.js';
import { modeUI, sortUI, renderList } from './ui/playlist.js';
import { maxUI } from './ui/window.js';
import { initAbout } from './ui/about.js';
import { startRecovery } from './ui/recovery.js';
import './ui/tooltip.js';
import './ui/info.js';
import './ui/step.js';
import './ui/clip.js';
import './ui/menus.js';
import './ui/keys.js';

modeUI(); sortUI(); renderList();
initPlayer();
maxUI();
initAbout();
startRecovery();
startupMark('init');
