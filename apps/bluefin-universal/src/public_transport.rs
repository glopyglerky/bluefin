//! A bounded native executor shared by public catalog reads and DNS admission.
use crate::protocol::Result;
use std::sync::OnceLock;

pub(crate) fn runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(2)
                .enable_all()
                .thread_name("bluefin-public-io")
                .build()
                .map_err(|_| "Public source execution is unavailable".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}
