// One question at a time, for what cannot be undone (replacing or deleting a file, dropping unsaved
// edits, ending a session) or a short text to type (a new name). App.svelte shows it.
type Ask = {
  title: string
  text: string
  ok: string
  /** A text field (a rename): its value goes to `answer`. Not a dangerous question then. */
  input?: { label: string; value: string }
  answer: (yes: boolean, value?: string) => void
}
export const question = $state({ ask: null as null | Ask })

export function confirm(title: string, text: string, ok: string): Promise<boolean> {
  return new Promise((answer) => {
    question.ask = {
      title,
      text,
      ok,
      answer: (yes) => {
        question.ask = null
        answer(yes)
      },
    }
  })
}

/** A short text from the user (a new name): null when cancelled or left empty. */
export function askText(title: string, label: string, value: string, ok: string): Promise<string | null> {
  return new Promise((answer) => {
    question.ask = {
      title,
      text: '',
      ok,
      input: { label, value },
      answer: (yes, v) => {
        question.ask = null
        answer(yes && v?.trim() ? v.trim() : null)
      },
    }
  })
}
