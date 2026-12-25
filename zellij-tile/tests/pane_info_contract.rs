use std::any::Any;
use zellij_tile::{native::with_host, prelude::get_pane_info};
use zellij_utils::{
    components::{ComponentPaths, Host, HostResponse},
    data::{PaneId, PaneInfo, PluginCommand, RenderResponse},
};

struct PaneHost {
    reply: Option<PaneInfo>,
    requested: Vec<PaneId>,
}
impl Host for PaneHost {
    fn command(&mut self, command: PluginCommand) -> HostResponse {
        let PluginCommand::GetPaneInfo(id) = command else {
            panic!("unexpected host command: {command:?}")
        };
        self.requested.push(id);
        HostResponse::PaneInfo(self.reply.take().map(Box::new))
    }
    fn paths(&self) -> ComponentPaths {
        ComponentPaths::default()
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any + Send> {
        self
    }
}

#[test]
fn native_pane_queries_preserve_present_and_absent_panes() {
    let pane = PaneInfo {
        id: 37,
        is_focused: true,
        title: "native pane".into(),
        pane_x: 9,
        pane_y: 4,
        ..PaneInfo::default()
    };
    for expected in [Some(pane), None] {
        let host = PaneHost {
            reply: expected.clone(),
            requested: vec![],
        };
        let invocation = with_host(Box::new(host), || {
            assert_eq!(get_pane_info(PaneId::Terminal(37)), expected);
            RenderResponse::Nothing
        });
        assert_eq!(invocation.result, Ok(RenderResponse::Nothing));
        let host = invocation
            .host
            .into_any()
            .downcast::<PaneHost>()
            .unwrap_or_else(|_| panic!("host ownership changed"));
        assert_eq!(host.requested, [PaneId::Terminal(37)]);
        assert!(host.reply.is_none());
    }
}

#[test]
fn native_responses_do_not_inline_complete_pane_snapshots() {
    assert!(
        std::mem::size_of::<HostResponse>() <= 512,
        "host response size: {}",
        std::mem::size_of::<HostResponse>()
    );
}
