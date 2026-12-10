use std::future::poll_fn;
use std::pin::Pin;
use std::task::Poll;

/// Runs `futures` at the same time on the current task and returns their outputs in the order
/// of `futures`. It needs no runtime: every wake polls each future that hasn't finished.
pub(crate) async fn join_all<F: Future>(futures: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut running: Vec<Pin<Box<F>>> = futures.into_iter().map(Box::pin).collect();
    let mut outputs: Vec<Option<F::Output>> = running.iter().map(|_| None).collect();

    poll_fn(|context| {
        let mut waiting = false;
        for (future, output) in running.iter_mut().zip(&mut outputs) {
            if output.is_none() {
                match future.as_mut().poll(context) {
                    Poll::Ready(ready) => *output = Some(ready),
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;

    // Nothing is waiting, so every output is there.
    outputs.into_iter().flatten().collect()
}
