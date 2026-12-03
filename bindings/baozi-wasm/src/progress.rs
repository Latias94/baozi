use std::sync::{Arc, OnceLock};

use baozi::{CancellationToken, Exporter, Importer};
use js_sys::Function;
use serde::{Deserialize, Deserializer, Serialize};
use wasm_bindgen::JsValue;

use crate::error::{Failure, encode};

#[derive(Clone, Default)]
pub(crate) struct Progress(Option<Arc<Observer>>);

impl<'de> Deserialize<'de> for Progress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Callback(#[serde(with = "serde_wasm_bindgen::preserve")] Function);

        Ok(Self(Option::<Callback>::deserialize(deserializer)?.map(
            |Callback(callback)| {
                Arc::new(Observer {
                    callback,
                    cancellation: CancellationToken::new(),
                    error: OnceLock::new(),
                })
            },
        )))
    }
}

impl Progress {
    pub fn importer(&self, importer: Importer) -> Importer {
        let Some(observer) = self.0.clone() else {
            return importer;
        };
        importer
            .with_cancellation(observer.cancellation.clone())
            .with_progress(move |event| {
                observer.report(event.stage, event.fraction, event.path.as_str())
            })
    }

    pub fn exporter(&self, exporter: Exporter) -> Exporter {
        let Some(observer) = self.0.clone() else {
            return exporter;
        };
        exporter
            .with_cancellation(observer.cancellation.clone())
            .with_progress(move |event| observer.report(event.stage, event.fraction, event.name))
    }

    pub fn finish<T>(&self, result: Result<T, Failure>) -> Result<T, JsValue> {
        // Return the callback's exception only after the cancelled native work has unwound.
        if let Some(error) = self.0.as_ref().and_then(|observer| observer.error.get()) {
            return Err(error.clone());
        }
        result.map_err(Into::into)
    }
}

struct Observer {
    callback: Function,
    cancellation: CancellationToken,
    error: OnceLock<JsValue>,
}

impl Observer {
    fn report(&self, stage: &str, fraction: Option<f32>, path: &str) {
        if !self.cancellation.is_cancelled() {
            let event = encode(&Event {
                stage,
                fraction,
                path,
            });
            if let Err(error) =
                event.and_then(|event| self.callback.call1(&JsValue::UNDEFINED, &event))
            {
                self.cancellation.cancel();
                let _ = self.error.set(error);
            }
        }
    }
}

#[derive(Serialize)]
struct Event<'a> {
    stage: &'a str,
    fraction: Option<f32>,
    path: &'a str,
}
