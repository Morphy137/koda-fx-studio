//! Minimal fixed-width text table.

const COLUMN_SEPARATOR: &str = "  ";

/// Renders `headers` and `rows` as left-aligned columns separated by two spaces.
pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let widths = column_widths(headers, rows);
    let mut lines = Vec::with_capacity(rows.len() + 2);
    lines.push(format_row(headers.iter().copied(), &widths));
    lines.push(
        widths
            .iter()
            .map(|width| "-".repeat(*width))
            .collect::<Vec<_>>()
            .join(COLUMN_SEPARATOR),
    );
    for row in rows {
        lines.push(format_row(row.iter().map(String::as_str), &widths));
    }
    lines.join("\n")
}

fn column_widths(headers: &[&str], rows: &[Vec<String>]) -> Vec<usize> {
    let mut widths: Vec<usize> = headers
        .iter()
        .map(|header| header.chars().count())
        .collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    widths
}

fn format_row<'a>(cells: impl Iterator<Item = &'a str>, widths: &[usize]) -> String {
    let padded: Vec<String> = cells
        .zip(widths)
        .map(|(cell, width)| format!("{cell:<width$}"))
        .collect();
    padded.join(COLUMN_SEPARATOR).trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_columns_to_the_widest_cell() {
        let rows = vec![
            vec!["a".to_owned(), "long cell".to_owned()],
            vec!["bbb".to_owned(), "x".to_owned()],
        ];
        let table = render_table(&["H1", "Header2"], &rows);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines[0], "H1   Header2");
        assert_eq!(lines[1], "---  ---------");
        assert_eq!(lines[2], "a    long cell");
        assert_eq!(lines[3], "bbb  x");
    }

    #[test]
    fn empty_table_prints_only_the_header() {
        let table = render_table(&["A", "B"], &[]);
        assert_eq!(table.lines().count(), 2);
    }
}
