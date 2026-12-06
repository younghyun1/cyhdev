//! Tests for the page parser: its results against parsing inline, with the
//! time each takes, and its concurrency bound across an interrupted run.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use futures::{StreamExt, stream::FuturesUnordered};
use url::Url;

use super::parse::Parser;
use crate::{
    error::{Error, Result, io_error},
    html,
    importer::common::parse_parallelism,
    storage,
};

/// Pages in flight, as in the historical crawl.
const WINDOW: usize = 128;
const COPIES: usize = 400;
const LINKS_PER_PAGE: usize = 300;

/// An index page shaped like the mirror's: a table of dated article links.
fn index_page() -> String {
    let mut page = String::from(
        "<html><head><meta charset=\"utf-8\"><title>조선중앙통신</title></head><body><table>",
    );
    for link in 0..LINKS_PER_PAGE {
        page.push_str(&format!(
            "<tr><td><a href=\"/item/2011/201101/news{:02}/20110101-{link:03}ee.html\">\
             조선로동당 중앙위원회 보도 {link}</a></td><td>주체100(2011)년 1월</td></tr>",
            link % 31
        ));
    }
    page.push_str("</table></body></html>");
    page
}

async fn count_links(path: &Path, base: &Url, parser: Option<&Parser>) -> Result<usize> {
    let Some(bytes) = storage::read_if_exists(path).await? else {
        return Err(Error::InvalidRecord(format!(
            "{} is missing",
            path.display()
        )));
    };
    let links = match parser {
        Some(parser) => {
            let base = base.clone();
            parser
                .run(move || html::links(&base, &html::decode(&bytes)))
                .await??
        }
        None => html::links(base, &html::decode(&bytes))?,
    };
    Ok(links.len())
}

/// Reads every page through a rolling window of futures on this one task, as
/// a discovery crawl does, and counts the links found.
async fn count_all(paths: &[PathBuf], base: &Url, parser: Option<&Parser>) -> Result<usize> {
    let mut pending = paths.iter();
    let mut in_flight = FuturesUnordered::new();
    let mut links = 0;
    loop {
        while in_flight.len() < WINDOW {
            let Some(path) = pending.next() else { break };
            in_flight.push(count_links(path, base, parser));
        }
        let Some(counted) = in_flight.next().await else {
            break;
        };
        links += counted?;
    }
    Ok(links)
}

/// Link totals and seconds taken, inline and then through the parser.
async fn measure(directory: &Path) -> Result<[(usize, f64); 2]> {
    let page = index_page();
    let mut paths = Vec::with_capacity(COPIES);
    for copy in 0..COPIES {
        let path = directory.join(format!("{copy}.html"));
        storage::write_atomic(&path, page.as_bytes()).await?;
        paths.push(path);
    }
    let base = Url::parse("http://www.kcna.co.jp/index-e.htm")?;
    let started = Instant::now();
    let inline = count_all(&paths, &base, None).await?;
    let inline_seconds = started.elapsed().as_secs_f64();
    let parser = Parser::new();
    let started = Instant::now();
    let pooled = count_all(&paths, &base, Some(&parser)).await?;
    Ok([
        (inline, inline_seconds),
        (pooled, started.elapsed().as_secs_f64()),
    ])
}

#[tokio::test]
async fn the_parser_finds_what_inline_parsing_finds() -> Result<()> {
    let directory =
        std::env::temp_dir().join(format!("kcna-archive-parse-test-{}", std::process::id()));
    let measured = measure(&directory).await;
    match tokio::fs::remove_dir_all(&directory).await {
        Ok(()) => {}
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(io_error(&directory)(source)),
    }
    let [(inline, inline_seconds), (pooled, pooled_seconds)] = measured?;
    // Shown with --nocapture. The ratio depends on the machine and its load,
    // so it is reported and not asserted.
    eprintln!(
        "parsed {COPIES} pages: inline {inline_seconds:.3} s, blocking pool {pooled_seconds:.3} s, {} workers",
        parse_parallelism()
    );
    assert_eq!(inline, COPIES * LINKS_PER_PAGE);
    assert_eq!(pooled, inline);
    Ok(())
}

/// Runs one job per permit, each waiting for all the others: it finishes only
/// if every permit is free.
async fn every_permit_is_free(parser: &Parser) -> bool {
    let permits = parse_parallelism();
    let together = Arc::new(Barrier::new(permits));
    let jobs = (0..permits)
        .map(|_| {
            let together = Arc::clone(&together);
            parser.run(move || {
                together.wait();
            })
        })
        .collect::<FuturesUnordered<_>>();
    let finished = tokio::time::timeout(Duration::from_secs(30), jobs.collect::<Vec<_>>()).await;
    finished.is_ok_and(|jobs| jobs.iter().all(Result::is_ok))
}

#[tokio::test]
async fn work_is_bounded_and_an_abandoned_page_gives_its_permit_back() -> Result<()> {
    let parser = Parser::new();
    let permits = parse_parallelism();
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let jobs = (0..permits * 4)
        .map(|job| {
            let (running, peak) = (Arc::clone(&running), Arc::clone(&peak));
            parser.run(move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(5));
                running.fetch_sub(1, Ordering::SeqCst);
                job
            })
        })
        .collect::<FuturesUnordered<_>>();
    let mut finished = Vec::with_capacity(permits * 4);
    for job in jobs.collect::<Vec<_>>().await {
        finished.push(job?);
    }
    finished.sort_unstable();
    assert_eq!(finished, (0..permits * 4).collect::<Vec<_>>());
    assert!(peak.load(Ordering::SeqCst) <= permits);

    // An interrupted run drops the future of a page that is being parsed.
    // The page finishes on its own thread and frees its permit.
    let held = Arc::new(Barrier::new(2));
    let release = Arc::clone(&held);
    let abandoned = parser.run(move || {
        release.wait();
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(50), abandoned)
            .await
            .is_err()
    );
    let unblock = tokio::task::spawn_blocking(move || {
        held.wait();
    });
    unblock.await?;
    assert!(every_permit_is_free(&parser).await);
    Ok(())
}
