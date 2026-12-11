//! Linux PAM boundary. Secrets stay in-process and are wiped after each attempt.
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
};
use zeroize::Zeroizing;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}
#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}
#[repr(C)]
struct Conversation {
    callback: unsafe extern "C" fn(
        c_int,
        *const *const Message,
        *mut *mut Response,
        *mut c_void,
    ) -> c_int,
    data: *mut c_void,
}
struct Credentials {
    user: CString,
    password: Option<Zeroizing<Vec<u8>>>,
    used: bool,
}
#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start_confdir(
        service: *const c_char,
        user: *const c_char,
        conv: *const Conversation,
        directory: *const c_char,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}
unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(pointer: *mut c_void);
}

unsafe extern "C" fn converse(
    count: c_int,
    messages: *const *const Message,
    output: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    // SAFETY: PAM supplies the arrays for this synchronous callback. Validate
    // lengths and pointers before access; return PAM_CONV_ERR on unsupported prompts.
    unsafe {
        if !(1..=32).contains(&count) || messages.is_null() || output.is_null() || data.is_null() {
            return 19;
        }
        *output = ptr::null_mut();
        let credentials = &mut *data.cast::<Credentials>();
        let responses = calloc(count as usize, size_of::<Response>()).cast::<Response>();
        if responses.is_null() {
            return 5;
        }
        for i in 0..count as usize {
            let message = *messages.add(i);
            let bytes = if message.is_null() {
                None
            } else {
                match (*message).style {
                    1 if !credentials.used => {
                        credentials.used = true;
                        credentials.password.as_ref().map(|p| p.as_slice())
                    }
                    2 => Some(credentials.user.as_bytes()),
                    3 | 4 => continue,
                    _ => None,
                }
            };
            let Some(bytes) = bytes.filter(|bytes| !bytes.contains(&0)) else {
                for j in 0..i {
                    let response = &mut *responses.add(j);
                    if !response.text.is_null() {
                        let len = CStr::from_ptr(response.text).to_bytes().len();
                        ptr::write_bytes(response.text, 0, len);
                        free(response.text.cast());
                    }
                }
                free(responses.cast());
                return 19;
            };
            let copy = calloc(bytes.len() + 1, 1).cast::<c_char>();
            if copy.is_null() {
                for j in 0..i {
                    let response = &mut *responses.add(j);
                    if !response.text.is_null() {
                        let len = CStr::from_ptr(response.text).to_bytes().len();
                        ptr::write_bytes(response.text, 0, len);
                        free(response.text.cast());
                    }
                }
                free(responses.cast());
                return 5;
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), copy.cast(), bytes.len());
            (*responses.add(i)).text = copy;
        }
        *output = responses;
        0
    }
}

pub(super) fn authenticate(
    user: &str,
    password: Option<Zeroizing<Vec<u8>>>,
    service: &CStr,
    directory: Option<&CStr>,
) -> bool {
    let Ok(user) = CString::new(user) else {
        return false;
    };
    let mut credentials = Credentials {
        user,
        password,
        used: false,
    };
    let conv = Conversation {
        callback: converse,
        data: (&mut credentials as *mut Credentials).cast(),
    };
    let mut handle = ptr::null_mut();
    // SAFETY: PAM retains these references only until pam_end below. Credentials
    // outlive the complete transaction and the callback never stores references.
    unsafe {
        let mut status = pam_start_confdir(
            service.as_ptr(),
            credentials.user.as_ptr(),
            &conv,
            directory.map_or(ptr::null(), CStr::as_ptr),
            &mut handle,
        );
        if status != 0 {
            if !handle.is_null() {
                pam_end(handle, status);
            }
            return false;
        }
        status = pam_authenticate(handle, 1); // PAM_DISALLOW_NULL_AUTHTOK
        if status == 0 {
            status = pam_acct_mgmt(handle, 0);
        }
        pam_end(handle, status);
        status == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pam_success_denial_and_account_denial() {
        let temp = tempfile::tempdir().unwrap();
        let directory = CString::new(temp.path().as_os_str().as_encoded_bytes()).unwrap();
        for (policy, expected) in [
            (
                "auth required pam_permit.so\naccount required pam_permit.so\n",
                true,
            ),
            (
                "auth required pam_deny.so\naccount required pam_permit.so\n",
                false,
            ),
            (
                "auth required pam_permit.so\naccount required pam_deny.so\n",
                false,
            ),
        ] {
            std::fs::write(temp.path().join("arch-test"), policy).unwrap();
            assert_eq!(
                authenticate(
                    "test-user",
                    Some(Zeroizing::new(b"test-only".to_vec())),
                    c"arch-test",
                    Some(&directory)
                ),
                expected
            );
        }
    }
    #[test]
    fn conversation_rejects_repeated_secret_prompts() {
        let mut credentials = Credentials {
            user: c"user".into(),
            password: Some(Zeroizing::new(b"test-only".to_vec())),
            used: true,
        };
        let message = Message {
            style: 1,
            text: c"Password:".as_ptr(),
        };
        let messages = [&message as *const Message];
        let mut output = ptr::null_mut();
        assert_eq!(
            unsafe {
                converse(
                    1,
                    messages.as_ptr(),
                    &mut output,
                    (&mut credentials as *mut Credentials).cast(),
                )
            },
            19
        );
        assert!(output.is_null());
    }
}
