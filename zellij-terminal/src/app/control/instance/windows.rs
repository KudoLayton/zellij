use std::path::Path;

use crate::app::control::instance::{answer, Handler};
use crate::app::control::ipc::Listeners;
use zellij_utils::pipe_pairs::AcceptGuard;

pub struct Guard(Option<AcceptGuard>);

impl Guard {
    pub fn serve(listeners: Listeners, handle: Handler) -> std::io::Result<Self> {
        let (guard, connections) = listeners.guarded_connections();
        std::thread::Builder::new()
            .name("app_control".to_owned())
            .spawn(move || {
                for (stream, reply) in connections {
                    answer(stream, reply, &*handle);
                }
            })?;
        Ok(Guard(Some(guard)))
    }

    pub fn release(&mut self, _control: &Path) {
        // Close both named pipe listeners before Holder releases the instance lock.
        drop(self.0.take());
    }
}
