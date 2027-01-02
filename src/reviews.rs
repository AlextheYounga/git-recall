pub(crate) enum NoteSection<'a> {
    Planning(&'a str),
    Review(&'a str),
}

pub(crate) fn sections(note: &str) -> Vec<NoteSection<'_>> {
    let mut sections = Vec::new();
    let mut planning = true;
    let mut section_start = 0usize;
    let mut offset = 0usize;

    for line in note.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        if content == "<!-- git-flow:review -->" {
            push_section(&mut sections, planning, &note[section_start..offset]);
            section_start = offset + line.len();
            planning = false;
        }
        offset += line.len();
    }
    push_section(&mut sections, planning, &note[section_start..]);
    sections
}

fn push_section<'a>(sections: &mut Vec<NoteSection<'a>>, planning: bool, text: &'a str) {
    if text.trim().is_empty() {
        return;
    }
    sections.push(if planning {
        NoteSection::Planning(text)
    } else {
        NoteSection::Review(text)
    });
}
