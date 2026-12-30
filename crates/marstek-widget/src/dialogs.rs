//! Questions and warnings.

use std::net::Ipv4Addr;

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                DialogBoxParamW, EndDialog, GWLP_USERDATA, GetDlgItem, GetDlgItemTextW, GetWindowLongPtrW, IDCANCEL,
                IDOK, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO,
                MESSAGEBOX_STYLE, MessageBoxW, SetDlgItemTextW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
                WM_COMMAND, WM_INITDIALOG,
            },
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const QUESTION_DIALOG: usize = 100;
const TEXT_ID: i32 = 101;
const ANSWER_ID: i32 = 102;
const ERROR_ID: i32 = 103;

/// Asks a question. `is_safe` makes "Yes" the default answer.
pub fn confirm(owner: Option<HWND>, question: &str, is_safe: bool) -> bool {
    let default = if is_safe { MESSAGEBOX_STYLE(0) } else { MB_DEFBUTTON2 };
    show(owner, question, MB_YESNO | MB_ICONQUESTION | default) == IDYES.0
}

/// Shows a warning.
pub fn warn(owner: HWND, text: &str) {
    show(Some(owner), text, MB_ICONWARNING);
}

/// Shows an error of the setup.
pub fn error(text: &str) {
    show(None, text, MB_ICONERROR);
}

fn show(owner: Option<HWND>, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    // SAFETY: the texts live until the call returns.
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(text),
            w!("Marstek Widget"),
            style | MB_SETFOREGROUND,
        )
    }
    .0
}

/// A question with a text field.
#[derive(Debug, Clone, Copy)]
pub struct Question<'a> {
    pub title: &'a str,
    pub text: &'a str,
    /// Answer to begin with.
    pub value: &'a str,
    /// Text of the button.
    pub button: &'a str,
    /// Accept only an IP address or nothing. The text explains an error.
    pub address_error: Option<&'a str>,
}

struct QuestionDialog<'a> {
    question: Question<'a>,
    answer: String,
}

/// Asks for a text. Returns `None` if the user has closed the window.
pub fn ask(owner: HWND, question: Question<'_>) -> Option<String> {
    let mut state = QuestionDialog {
        question,
        answer: String::new(),
    };
    // SAFETY: `state` lives until the dialog is closed, and only the dialog uses it meanwhile.
    let result = unsafe {
        let module: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let template = PCWSTR(QUESTION_DIALOG as *const u16);
        DialogBoxParamW(
            Some(module),
            template,
            Some(owner),
            Some(on_dialog_message),
            LPARAM(&raw mut state as isize),
        )
    };
    (result == IDOK.0 as isize).then_some(state.answer)
}

unsafe extern "system" fn on_dialog_message(dialog: HWND, message: u32, wide: WPARAM, long: LPARAM) -> isize {
    let result = match message {
        WM_INITDIALOG => {
            // SAFETY: `ask` passes the state, and the dialog belongs to this thread.
            unsafe {
                SetWindowLongPtrW(dialog, GWLP_USERDATA, long.0);
                initialize(dialog, &*(long.0 as *const QuestionDialog<'_>))
            }
        }
        WM_COMMAND if (wide.0 & 0xFFFF) as i32 == IDOK.0 => {
            // SAFETY: the state was stored while the dialog was being created.
            unsafe {
                save(
                    dialog,
                    &mut *(GetWindowLongPtrW(dialog, GWLP_USERDATA) as *mut QuestionDialog<'_>),
                )
            }
        }
        // SAFETY: the dialog belongs to this thread.
        WM_COMMAND if (wide.0 & 0xFFFF) as i32 == IDCANCEL.0 => unsafe { EndDialog(dialog, IDCANCEL.0 as isize) },
        _ => return 0,
    };
    if let Err(error) = result {
        log::warn!("The dialog failed: {error}");
    }
    isize::from(message != WM_INITDIALOG) // the focus is already set
}

fn initialize(dialog: HWND, state: &QuestionDialog<'_>) -> Result<()> {
    let question = &state.question;
    // SAFETY: the dialog belongs to this thread, and the texts live until the calls return.
    unsafe {
        SetWindowTextW(dialog, &HSTRING::from(question.title))?;
        SetDlgItemTextW(dialog, TEXT_ID, &HSTRING::from(question.text.replace('\n', "\r\n")))?;
        SetDlgItemTextW(dialog, ANSWER_ID, &HSTRING::from(question.value))?;
        SetDlgItemTextW(dialog, IDOK.0, &HSTRING::from(question.button))?;
        let _ = SetForegroundWindow(dialog);
        SetFocus(Some(GetDlgItem(Some(dialog), ANSWER_ID)?))?;
    }
    Ok(())
}

fn save(dialog: HWND, state: &mut QuestionDialog<'_>) -> Result<()> {
    let mut buffer = [0; 64];
    // SAFETY: the dialog belongs to this thread, and the length of the buffer is passed together with it.
    unsafe {
        let length = GetDlgItemTextW(dialog, ANSWER_ID, &mut buffer) as usize;
        let answer = String::from_utf16_lossy(&buffer[..length]).trim().to_owned();
        let is_address = || answer.is_empty() || answer.parse::<Ipv4Addr>().is_ok();
        if let Some(error) = state.question.address_error.filter(|_| !is_address()) {
            SetDlgItemTextW(dialog, ERROR_ID, &HSTRING::from(error))
        } else {
            state.answer = answer;
            EndDialog(dialog, IDOK.0 as isize)
        }
    }
}
