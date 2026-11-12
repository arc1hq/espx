use espx_core::hub::{Cursor, Filter, Hub, Sequenced, SessionId};
use espx_core::Error;
use gpui::{Context, Task};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

const READ_WAIT: Duration = Duration::from_millis(200);
const READ_BATCH: usize = 400;
const PUMP: Duration = Duration::from_millis(50);

pub fn pump<T: 'static, U: Send + 'static>(
    receiver: Receiver<U>,
    cx: &mut Context<T>,
    apply: impl Fn(&mut T, Vec<U>, &mut Context<T>) + 'static,
) -> Task<gpui::Result<()>> {
    cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(PUMP).await;
        let mut updates = Vec::new();
        let finished = loop {
            match receiver.try_recv() {
                Ok(update) => updates.push(update),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        if !updates.is_empty() {
            this.update(cx, |model, cx| apply(model, updates, cx))?;
        }
        if finished {
            return Ok(());
        }
    })
}

pub fn since_boot(hub: &Hub, session: SessionId) -> Result<Cursor, Error> {
    let filter = Filter {
        since_boot: true,
        ..Filter::default()
    };
    Ok(hub
        .read(session, Cursor::START, 0, Duration::ZERO, &filter)?
        .next)
}

pub fn follow(
    hub: &Hub,
    session: SessionId,
    cursor: &mut Cursor,
    cancel: &AtomicBool,
    mut each: impl FnMut(Sequenced),
) -> Result<(), Error> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Interrupted);
        }
        let batch = match hub.read(session, *cursor, READ_BATCH, READ_WAIT, &Filter::default()) {
            Ok(batch) => batch,
            Err(Error::SessionClosed(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        *cursor = batch.next;
        batch.events.into_iter().for_each(&mut each);
    }
}
