// Loaded first. Tells the app the page is up (a restarted copy that fails before this stops instead
// of restarting again), and passes uncaught errors to it, which reports them if the user agreed to
// crash reports.
import { invoke } from './core.js';

invoke('page_ready').catch(() => {});
const seen = new Set();
function pageError(e) {
  const x = e.reason || e.error || {}, message = String(x.message || e.message || x);
  if (seen.size >= 10 || seen.has(message)) return;
  seen.add(message);
  invoke('report_page_error', { name: String(x.name || 'Error'), message, stack: String(x.stack || '') }).catch(() => {});
}
addEventListener('error', pageError);
addEventListener('unhandledrejection', pageError);
