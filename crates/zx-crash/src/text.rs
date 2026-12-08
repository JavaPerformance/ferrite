//! The report as text: Markdown for files and the play report, and a
//! compact form for a model to put into words.

use std::fmt::Write as _;

use crate::Report;

fn moment(frame: u64, sub: u64) -> String {
    if sub > 0 { format!("frame {frame} +{sub}") } else { format!("frame {frame}") }
}

pub(crate) fn markdown(r: &Report) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "## Why did it crash?\n");
    let _ = writeln!(s, "{}\n", r.summary);
    if let Some(c) = &r.culprit {
        let _ = writeln!(
            s,
            "**The line:** `{}`{}{}\n",
            c.at(),
            c.function.as_ref().map(|f| format!(" in `{f}`")).unwrap_or_default(),
            c.text.as_ref().map(|t| format!(": `{t}`")).unwrap_or_default()
        );
    }
    if !r.evidence.is_empty() {
        let _ = writeln!(s, "### Evidence\n");
        let _ = writeln!(s, "| When | What | Line |");
        let _ = writeln!(s, "|---|---|---|");
        for e in &r.evidence {
            let _ = writeln!(
                s,
                "| {} | {} | {} |",
                moment(e.frame, e.sub),
                e.what.replace('|', "\\|"),
                e.source.as_ref().map(|x| format!("`{}`", x.at())).unwrap_or_default()
            );
        }
        s.push('\n');
    }
    if !r.last.is_empty() {
        let _ = writeln!(s, "### The last instructions\n");
        let _ = writeln!(s, "```");
        for l in &r.last {
            let _ = writeln!(
                s,
                "{:>14}  {:04X}  {:<16} SP={:04X} ({:04X}){}{}",
                moment(l.frame, l.sub),
                l.pc,
                l.instruction,
                l.sp,
                l.top,
                l.bank.map(|b| format!(" bank {b}")).unwrap_or_default(),
                l.source.as_ref().map(|x| format!("  {x}")).unwrap_or_default()
            );
        }
        let _ = writeln!(s, "```");
    }
    s
}

pub(crate) fn for_model(r: &Report) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "crash walk-back (deterministic; explain it in plain words, citing the lines and moments):");
    let _ = writeln!(s, "sign: {}; noticed at {}", r.sign.id(), moment(r.noticed_frame, r.noticed_sub));
    let _ = writeln!(s, "cause: {:?}", r.cause);
    let _ = writeln!(s, "summary: {}", r.summary);
    if let Some(c) = &r.culprit {
        let _ = writeln!(s, "culprit line: {}{}", c.at(), c.text.as_ref().map(|t| format!("  `{t}`")).unwrap_or_default());
    }
    let _ = writeln!(s, "evidence (moment: what [line]):");
    for e in &r.evidence {
        let _ = writeln!(
            s,
            "- {}: {}{}",
            moment(e.frame, e.sub),
            e.what,
            e.source.as_ref().map(|x| format!(" [{}]", x.at())).unwrap_or_default()
        );
    }
    let _ = writeln!(s, "last instructions (oldest first):");
    for l in r.last.iter().rev().take(12).rev() {
        let _ = writeln!(
            s,
            "  {} {:04X} {} SP={:04X} top={:04X}{}",
            moment(l.frame, l.sub),
            l.pc,
            l.instruction,
            l.sp,
            l.top,
            l.source.as_ref().map(|x| format!(" {x}")).unwrap_or_default()
        );
    }
    s
}
