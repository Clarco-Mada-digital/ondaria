import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { startTranslation } from './lib/i18n.js';
import { applyAppearance } from './lib/theme.svelte.js';

applyAppearance();
startTranslation();
mount(App, { target: document.getElementById('app') });
