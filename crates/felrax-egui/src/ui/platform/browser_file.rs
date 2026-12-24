use js_sys::{Promise, Uint8Array};
use std::{cell::RefCell, future::Future, rc::Rc};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Event, File, HtmlInputElement};

pub struct BrowserFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub struct BrowserFileHandle {
    pub name: String,
    pub file: File,
    pub size_bytes: u64,
}

pub fn pick_file(
    accept: &str,
    max_bytes: u64,
) -> Result<impl Future<Output = Result<Option<BrowserFile>, String>> + 'static, String> {
    let selected = pick_file_handle(accept, max_bytes)?;
    Ok(async move {
        let Some(file) = selected.await? else {
            return Ok(None);
        };
        let buffer = JsFuture::from(file.file.array_buffer())
            .await
            .map_err(js_error)?;
        let bytes = Uint8Array::new(&buffer).to_vec();
        if bytes.len() as u64 > max_bytes {
            return Err("Selected file exceeds the size limit.".to_owned());
        }
        Ok(Some(BrowserFile {
            name: file.name,
            bytes,
        }))
    })
}

pub fn pick_file_handle(
    accept: &str,
    max_bytes: u64,
) -> Result<impl Future<Output = Result<Option<BrowserFileHandle>, String>> + 'static, String> {
    let selected = pick_file_element(accept, max_bytes)?;
    Ok(async move {
        let Some(file) = selected.await? else {
            return Ok(None);
        };
        let size_bytes = file.size() as u64;
        let name = file.name();
        Ok(Some(BrowserFileHandle {
            name,
            file,
            size_bytes,
        }))
    })
}

pub async fn read_file_range(file: &File, offset: u64, length: u32) -> Result<Vec<u8>, String> {
    let end = offset
        .checked_add(u64::from(length))
        .ok_or_else(|| "File range is out of bounds.".to_owned())?;
    let blob = file
        .slice_with_f64_and_f64(offset as f64, end as f64)
        .map_err(js_error)?;
    let buffer = JsFuture::from(blob.array_buffer())
        .await
        .map_err(js_error)?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

fn pick_file_element(
    accept: &str,
    max_bytes: u64,
) -> Result<impl Future<Output = Result<Option<File>, String>> + 'static, String> {
    let window = web_sys::window().ok_or_else(|| "Browser window is unavailable.".to_owned())?;
    let document = window
        .document()
        .ok_or_else(|| "Browser document is unavailable.".to_owned())?;
    let input = document
        .create_element("input")
        .map_err(js_error)?
        .dyn_into::<HtmlInputElement>()
        .map_err(|_| "Could not create the browser file picker.".to_owned())?;
    input.set_type("file");
    input.set_accept(accept);
    input
        .set_attribute("style", "display:none")
        .map_err(js_error)?;
    document
        .body()
        .ok_or_else(|| "Browser document body is unavailable.".to_owned())?
        .append_child(&input)
        .map_err(js_error)?;

    let resolve_slot = Rc::new(RefCell::new(None::<js_sys::Function>));
    let reject_slot = Rc::new(RefCell::new(None::<js_sys::Function>));
    let resolve_for_executor = resolve_slot.clone();
    let reject_for_executor = reject_slot.clone();
    let promise = Promise::new(&mut move |resolve, reject| {
        *resolve_for_executor.borrow_mut() = Some(resolve);
        *reject_for_executor.borrow_mut() = Some(reject);
    });

    let change_input = input.clone();
    let change_resolve = resolve_slot.clone();
    let change_reject = reject_slot.clone();
    let on_change = Closure::<dyn FnMut(Event)>::new(move |_| {
        let Some(file) = change_input.files().and_then(|files| files.get(0)) else {
            if let Some(resolve) = change_resolve.borrow().as_ref() {
                let _ = resolve.call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED);
            }
            return;
        };
        if file.size() > max_bytes as f64 {
            let limit = if max_bytes >= 1024 * 1024 * 1024 {
                format!("{} GiB", max_bytes / (1024 * 1024 * 1024))
            } else {
                format!("{} MiB", max_bytes.div_ceil(1024 * 1024))
            };
            if let Some(reject) = change_reject.borrow().as_ref() {
                let error = JsValue::from_str(&format!("Selected file exceeds the {limit} limit."));
                let _ = reject.call1(&JsValue::UNDEFINED, &error);
            }
            return;
        }
        if let Some(resolve) = change_resolve.borrow().as_ref() {
            let _ = resolve.call1(&JsValue::UNDEFINED, file.as_ref());
        }
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));

    let cancel_resolve = resolve_slot;
    let on_cancel = Closure::<dyn FnMut(Event)>::new(move |_| {
        if let Some(resolve) = cancel_resolve.borrow().as_ref() {
            let _ = resolve.call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED);
        }
    });
    input.set_oncancel(Some(on_cancel.as_ref().unchecked_ref()));
    input.click();

    Ok(async move {
        let selected = JsFuture::from(promise).await;
        input.set_onchange(None);
        input.set_oncancel(None);
        if let Some(parent) = input.parent_node() {
            let _ = parent.remove_child(&input);
        }
        drop(on_change);
        drop(on_cancel);
        let selected = selected.map_err(js_error)?;

        if selected.is_undefined() || selected.is_null() {
            return Ok(None);
        }
        selected
            .dyn_into::<File>()
            .map(Some)
            .map_err(|_| "The browser did not return a file.".to_owned())
    })
}

fn js_error(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            error
                .dyn_ref::<js_sys::Error>()
                .and_then(|error| error.message().as_string())
        })
        .unwrap_or_else(|| "Browser file operation failed.".to_owned())
}
