use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use companies::{simulate_operating_company, OperatingCompanyConfig};

const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// Start a loopback-only local product prototype. It does not expose customer
/// data to a network interface or implement user accounts/payment processing.
pub fn run(port: u16) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("ERS local simulator: http://127.0.0.1:{port}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if let Err(error) = handle(stream, port) {
                    eprintln!("request failed: {error}");
                }
            }
            Err(error) => eprintln!("connection failed: {error}"),
        }
    }
    Ok(())
}

fn handle(stream: TcpStream, port: u16) -> Result<(), Box<dyn std::error::Error>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let mut content_length = 0_usize;
    let mut origin = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(usize::MAX);
            }
            if name.eq_ignore_ascii_case("origin") {
                origin = Some(value.trim().to_owned());
            }
        }
    }

    if origin.as_deref().is_some_and(|value| {
        value != format!("http://127.0.0.1:{port}") && value != format!("http://localhost:{port}")
    }) {
        return respond(
            &mut reader,
            403,
            "application/json",
            br#"{"error":"origin rejected"}"#,
        );
    }

    match (method, path) {
        ("GET", "/") => {
            let html = dashboard_html()?;
            respond(
                &mut reader,
                200,
                "text/html; charset=utf-8",
                html.as_bytes(),
            )
        }
        ("POST", "/simulate") => {
            if content_length == 0 || content_length > MAX_REQUEST_BYTES {
                return respond(
                    &mut reader,
                    413,
                    "application/json",
                    br#"{"error":"request body must be 1..65536 bytes"}"#,
                );
            }
            let mut body = vec![0_u8; content_length];
            reader.read_exact(&mut body)?;
            match serde_json::from_slice::<OperatingCompanyConfig>(&body) {
                Ok(config) => match simulate_operating_company(config) {
                    Ok(report) => {
                        let json = serde_json::to_vec(&report)?;
                        respond(&mut reader, 200, "application/json", &json)
                    }
                    Err(error) => {
                        let body = serde_json::json!({"error": error.to_string()}).to_string();
                        respond(&mut reader, 422, "application/json", body.as_bytes())
                    }
                },
                Err(error) => {
                    let body =
                        serde_json::json!({"error": format!("invalid scenario JSON: {error}")})
                            .to_string();
                    respond(&mut reader, 400, "application/json", body.as_bytes())
                }
            }
        }
        _ => respond(
            &mut reader,
            404,
            "application/json",
            br#"{"error":"not found"}"#,
        ),
    }
}

fn respond(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let phrase = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        422 => "Unprocessable Content",
        _ => "Internal Server Error",
    };
    let stream = reader.get_mut();
    write!(stream, "HTTP/1.1 {status} {phrase}\r\n")?;
    write!(stream, "Content-Type: {content_type}\r\n")?;
    write!(stream, "Content-Length: {}\r\n", body.len())?;
    write!(stream, "Cache-Control: no-store\r\nConnection: close\r\n")?;
    write!(stream, "X-Content-Type-Options: nosniff\r\n")?;
    write!(stream, "Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'\r\n\r\n")?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn dashboard_html() -> Result<String, serde_json::Error> {
    let config = serde_json::to_string_pretty(&OperatingCompanyConfig::default())?;
    Ok(format!(
        r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>ERS Local Company Simulator</title>
<style>body{{font:16px system-ui;max-width:980px;margin:2rem auto;padding:0 1rem;color:#17212b}}textarea{{width:100%;height:30rem;font:13px monospace}}button{{padding:.65rem 1rem;margin:.8rem 0}}pre{{white-space:pre-wrap;background:#f3f5f7;padding:1rem}}</style>
<h1>ERS Local Company Simulator</h1>
<p>Local prototype. Edit a synthetic company scenario as JSON, run it, and inspect the report. No data leaves this computer.</p>
<label for="scenario">Scenario configuration</label><textarea id="scenario">{config}</textarea>
<button id="run">Run simulation</button><pre id="report">Report appears here.</pre>
<script>document.querySelector('#run').onclick=async()=>{{const out=document.querySelector('#report');try{{const r=await fetch('/simulate',{{method:'POST',headers:{{'Content-Type':'application/json'}},body:document.querySelector('#scenario').value}});const data=await r.json();out.textContent=JSON.stringify(data,null,2)}}catch(e){{out.textContent=String(e)}}}};</script>
"#
    ))
}
