'use strict';
// Hold the Copilot key to talk to Bloop (Windows only). The Copilot key sends Win+Shift+F23, a hotkey Windows keeps for
// itself, so a small PowerShell helper hooks the keyboard and swallows F23 (Windows then does not open Copilot) and
// reports when the key goes down and comes back up. The recording and speech-to-text happen in Bloop's window (stt-worker.js).
// The helper prints one line per event: READY, DOWN, UP, ERROR:<why>.
const { spawn } = require('child_process');

// No backticks or dollar-brace in here: it is a JS template string.
const PS = String.raw`
$ErrorActionPreference = 'Stop'
try {
  Add-Type -TypeDefinition @"
using System; using System.Threading; using System.Runtime.InteropServices;
public static class BloopTalk {
  delegate IntPtr HookProc(int n, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct KB { public uint vk, scan, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr hwnd; public uint msg; public IntPtr w, l; public uint time; public int x, y; }
  [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int id, HookProc fn, IntPtr mod, uint tid);
  [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int n, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern int GetMessage(out MSG m, IntPtr h, uint a, uint b);
  [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandle(string n);
  static HookProc keep; static IntPtr hook; static bool down; static readonly object outLock = new object();
  static void Say(string s) { lock (outLock) { Console.Out.WriteLine(s); Console.Out.Flush(); } }
  static IntPtr OnKey(int n, IntPtr w, IntPtr l) {
    if (n >= 0) {
      KB k = (KB)Marshal.PtrToStructure(l, typeof(KB));
      if (k.vk == 0x86 && (k.flags & 0x10) == 0) { // F23 from the keyboard (not injected)
        bool press = w == (IntPtr)0x100 || w == (IntPtr)0x104;
        if (press && !down) { down = true; ThreadPool.QueueUserWorkItem(_ => Say("DOWN")); }
        else if (!press && down) { down = false; ThreadPool.QueueUserWorkItem(_ => Say("UP")); }
        return (IntPtr)1; // swallowed: Windows never sees F23, so Copilot does not open
      }
    }
    return CallNextHookEx(hook, n, w, l);
  }
  public static void Run() {
    // Bloop holds our stdin open; when it goes away (even a crash), stop so the Copilot key is not left swallowed.
    var watch = new Thread(() => { while (Console.In.Read() >= 0) { } Environment.Exit(0); });
    watch.IsBackground = true; watch.Start();
    keep = OnKey; hook = SetWindowsHookEx(13, keep, GetModuleHandle(null), 0);
    if (hook == IntPtr.Zero) throw new Exception("could not watch the keyboard");
    Say("READY");
    MSG m; while (GetMessage(out m, IntPtr.Zero, 0, 0) > 0) { }
  }
}
"@
  [BloopTalk]::Run()
} catch { [Console]::Out.WriteLine('ERROR:' + ($_.Exception.Message -replace '[\r\n]+', ' ')) }
`;

module.exports = function createTalk({ onEvent }) {
  let proc = null;
  // one line from the helper -> { type: 'ready' | 'down' | 'up' | 'error', text? }
  function parse(line) {
    if (line === 'READY') return { type: 'ready' };
    if (line === 'DOWN') return { type: 'down' };
    if (line === 'UP') return { type: 'up' };
    if (line.startsWith('ERROR:')) return { type: 'error', text: 'Hold-to-talk: ' + line.slice(6).trim() };
    return null;
  }
  function start() {
    if (process.platform !== 'win32') return { ok: false, error: 'Talking with the Copilot key works on Windows only.' };
    if (proc) return { ok: true };
    const p = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', Buffer.from(PS, 'utf16le').toString('base64')], { windowsHide: true });
    proc = p;
    let buf = '';
    p.stdout.on('data', (d) => {
      buf += d;
      for (let i; (i = buf.indexOf('\n')) >= 0; buf = buf.slice(i + 1)) { const ev = parse(buf.slice(0, i).trim()); if (ev) onEvent(ev); }
    });
    p.on('error', (e) => onEvent({ type: 'error', text: 'Hold-to-talk could not start: ' + e.message }));
    p.on('exit', () => { if (proc === p) proc = null; });
    return { ok: true };
  }
  function stop() { if (proc) { proc.kill(); proc = null; } }
  return { start, stop, parse };
};
