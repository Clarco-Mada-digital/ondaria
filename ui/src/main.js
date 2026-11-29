import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { applyAppearance } from './lib/theme.svelte.js';

applyAppearance();
mount(App, { target: document.getElementById('app') });
