//! 向 OBS 要一张它正在推的画面（施工 LV-80）：观众看到什么就是什么，没有推出去的东西不在里面。不认识直播和核心。
//!
//! 走 OBS 自带的 WebSocket 服务（协议 5.x，端口默认 4455，只连本机）：
//!
//! - [`access`]：服务开没开、端口、密码，从 OBS 自己的配置文件读，用户什么都不用填。密码只在内存里，调试输出、报错里都没有。
//! - [`wire`]：一条 WebSocket，隔在接口后面，测试里换成假的。
//! - [`client`]：握手（要密码的照协议加盐应答）、问当前的场景、要一张截图。连接留着重用，断了下一次要的时候再连；连不上的
//!   歇一会儿再试；从头到尾有总的时限。
//!
//! 库都是同步的、阻塞的，调用的一方给时限。

pub mod access;
pub mod client;
pub mod wire;

pub use access::{Access, ConfigFiles, Finder, Found};
pub use client::{Format, Obs, REST_MS, Trouble, View};
pub use wire::{Dial, Tcp, Wire, WireError};
