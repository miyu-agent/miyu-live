//! 向 OBS 要几张画面，量用了多久、多大（施工 LV-80；真的 OBS 由人来跑）。
//!
//! ```text
//! cargo run -p live-obs --example shot -- <存到哪个文件.jpg> [几张] [宽] [质量] [OBS 的配置文件]
//! ```
//!
//! 不写配置文件的照这台机器上 OBS 的标准位置找。密码不打印。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use live_obs::{ConfigFiles, Format, Obs, Tcp};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first() else {
        eprintln!("用法：shot <存到哪个文件.jpg> [几张] [宽] [质量] [OBS 的配置文件]");
        std::process::exit(2);
    };
    let number = |at: usize, default: u32| {
        args.get(at)
            .and_then(|text| text.parse().ok())
            .unwrap_or(default)
    };
    let (count, width) = (number(1, 3), number(2, 1280));
    let quality = u8::try_from(number(3, 80)).unwrap_or(80);
    let files = args.get(4).map_or_else(ConfigFiles::standard, |file| {
        ConfigFiles::at(vec![PathBuf::from(file)])
    });
    let mut obs = Obs::new(Box::new(files), Box::new(Tcp));
    println!("配置：{:?}", obs.found());
    for n in 1..=count {
        let began = Instant::now();
        let got = obs.view(0, Duration::from_secs(1)).and_then(|mut view| {
            let small = view.picture(Format::Png, 64)?;
            let small_ms = began.elapsed().as_millis();
            Ok((
                small.len(),
                small_ms,
                view.picture(Format::Jpeg(quality), width)?,
            ))
        });
        match got {
            Ok((small, small_ms, picture)) => {
                println!(
                    "第 {n} 张：小的 {small} 字节（到这里 {small_ms} 毫秒），大的 {} 字节，一共 {} 毫秒",
                    picture.len(),
                    began.elapsed().as_millis()
                );
                if let Err(error) = std::fs::write(out, &picture) {
                    eprintln!("写不进 {out}：{error}");
                }
            }
            Err(why) => println!(
                "第 {n} 张：没有拿到，{why:?}（{} 毫秒）",
                began.elapsed().as_millis()
            ),
        }
    }
}
