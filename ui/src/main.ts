import './fonts.css';
import { mount } from 'svelte';
import App from './App.svelte';
import 'overlayscrollbars/overlayscrollbars.css';
import './style.css';
import './theme.svelte';
import { demo, tauri } from './transport';
import { fitWindow } from './windowScale';
if (tauri && navigator.userAgent.includes('Linux')) document.documentElement.dataset.platform = 'linux';
// macOS draws its window buttons over the page (no title bar), see tauri.macos.conf.json.
else if (tauri && navigator.userAgent.includes('Mac OS X')) document.documentElement.dataset.platform = 'macos';
const target = document.getElementById('app')!;
if (tauri || demo) fitWindow(target);
mount(App, { target });
