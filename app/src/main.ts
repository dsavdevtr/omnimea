import '@fontsource/inter/400.css'
import '@fontsource/inter/500.css'
import '@fontsource/inter/600.css'
import '@fontsource/inter/700.css'
import '@fontsource/jetbrains-mono/400.css'
import '@fontsource/jetbrains-mono/700.css'
import '@xterm/xterm/css/xterm.css'
import './app.css'
import { mount } from 'svelte'
import App from './App.svelte'
import { ios } from './api'

// iOS lays the keyboard over the page instead of shrinking it: the page takes the visible height,
// so the terminal and its key row stay above the keyboard (Android shrinks it natively).
if (ios && window.visualViewport) {
  const vv = window.visualViewport
  const fit = () => {
    document.documentElement.style.setProperty('height', `${vv.height}px`)
    window.scrollTo(0, 0) // iOS also scrolls the page to show the focused field
  }
  vv.addEventListener('resize', fit)
  fit()
}

mount(App, { target: document.getElementById('app')! })
