// The middle mouse button closes, as in a browser (tabs, a host's connections, agents): on its
// release (auxclick); its press does nothing else (no autoscroll, no paste on Linux).

/** Props for an element the middle button closes: `{...middleCloses(() => close())}`. */
export function middleCloses(close: () => unknown) {
  return {
    onmousedown: (e: MouseEvent) => {
      if (e.button === 1) e.preventDefault()
    },
    onauxclick: (e: MouseEvent) => {
      if (e.button !== 1) return
      e.preventDefault()
      e.stopPropagation()
      void close()
    },
  }
}
