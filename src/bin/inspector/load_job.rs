//! Nur der Besitzer eines Auftrags kann dessen Ergebnis übernehmen.
use eframe::egui;
use skysaga_inspector::bpc_assets::Cancellation;
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{self, Receiver, Sender, TryRecvError},
};

type Task = Box<dyn FnOnce() + Send>;
// Drei sichtbare Miniaturen lassen einen Platz für die Auswahl frei.
pub(super) const WORKERS: usize = 4;

fn queue() -> &'static Sender<Task> {
    static QUEUE: OnceLock<Sender<Task>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, jobs) = mpsc::channel::<Task>();
        let jobs = Arc::new(Mutex::new(jobs));
        for n in 0..WORKERS {
            let jobs = jobs.clone();
            let _ = std::thread::Builder::new()
                .name(format!("asset-{n}"))
                .spawn(move || {
                    loop {
                        // Nur die Übergabe ist exklusiv. Lesen und Dekodieren dürfen parallel laufen.
                        let task = jobs.lock().unwrap().recv();
                        let Ok(task) = task else { break };
                        task();
                    }
                });
        }
        sender
    })
}

pub(super) struct LoadJob<T> {
    receiver: Receiver<Result<T, String>>,
    cancel: Cancellation,
}

impl<T: Send + 'static> LoadJob<T> {
    pub fn start(
        ctx: &egui::Context,
        load: impl FnOnce(Cancellation) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let cancel = Cancellation::default();
        let token = cancel.clone();
        let repaint = ctx.clone();
        let reply = sender.clone();
        let job = move || {
            if token.check().is_err() {
                return;
            }
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(token.clone())))
                    .unwrap_or_else(|_| Err("Ladevorgang unerwartet unterbrochen.".into()));
            if token.check().is_ok() && reply.send(result).is_ok() {
                repaint.request_repaint();
            }
        };
        if let Err(error) = queue().send(Box::new(job)) {
            let _ = sender.send(Err(format!("Ladeauftrag konnte nicht starten. {error}")));
            ctx.request_repaint();
        }
        Self { receiver, cancel }
    }

    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.receiver.try_recv() {
            Ok(value) => Some(value),
            Err(TryRecvError::Disconnected) => Some(Err("Ladevorgang unterbrochen.".into())),
            Err(TryRecvError::Empty) => None,
        }
    }
}

impl<T> Drop for LoadJob<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
