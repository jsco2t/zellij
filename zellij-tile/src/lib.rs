//! Native Rust component API and UI widgets for Tessera.
pub mod native;
pub mod prelude;
pub mod shim;
pub mod ui_components;
pub use zellij_utils::components::{ZellijPlugin, ZellijSharedPlugin, ZellijWorker};
pub use zellij_utils::graphemes;

/// Write UI output into the current component callback's render buffer.
#[macro_export]
macro_rules! component_print {
    ($($arg:tt)*) => { $crate::native::emit(format_args!($($arg)*)) };
}
#[macro_export]
macro_rules! component_println {
    () => {$crate::native::emit(format_args!("\n"))};
    ($($arg:tt)*) => {{ $crate::native::emit(format_args!($($arg)*)); $crate::native::emit(format_args!("\n")); }};
}

/// Record component stderr through its host, independently of rendered output.
#[macro_export]
macro_rules! component_eprintln {
    () => {$crate::native::log(format_args!(""))};
    ($($arg:tt)*) => {$crate::native::log(format_args!($($arg)*))};
}

/// Expose a native factory without global registration or initialization side effects.
#[macro_export]
macro_rules! register_plugin {
    ($t:ty) => { $crate::register_plugin!($t, workers = []); };
    ($t:ty, workers = [$($worker:expr),* $(,)?]) => {
        pub fn component_descriptor() -> $crate::native::ComponentDescriptor {
            fn factory() -> Box<dyn $crate::native::Component> {
                Box::new($crate::native::Regular(<$t>::default()))
            }
            $crate::native::ComponentDescriptor { factory, shared:false, workers:&[$($worker),*] }
        }
    };
}
#[macro_export]
macro_rules! register_shared_plugin {
    ($t:ty) => {
        pub fn component_descriptor() -> $crate::native::ComponentDescriptor {
            fn factory() -> Box<dyn $crate::native::Component> {
                Box::new($crate::native::Shared(<$t>::default()))
            }
            $crate::native::ComponentDescriptor {
                factory,
                shared: true,
                workers: &[],
            }
        }
    };
}
#[macro_export]
macro_rules! register_worker {
    ($worker:ty,$worker_name:ident,$worker_descriptor:ident) => {
        fn $worker_name() -> Box<dyn $crate::native::Component> {
            Box::new($crate::native::Worker(<$worker>::default()))
        }
        const $worker_descriptor: $crate::native::WorkerDescriptor =
            $crate::native::WorkerDescriptor {
                name: stringify!($worker_name),
                factory: $worker_name,
            };
    };
}
