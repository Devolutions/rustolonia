//! `TableView`: a list box with a column header row, per-column cell
//! templates and resizable columns.

use crate::props::{self, p};
use crate::tree::{NodeId, Ui};
use crate::types::Kind;
use crate::value::{GridLength, GridUnit, Value};
use std::rc::Rc;

pub fn columns_prop() -> crate::props::Prop {
    props::prop("Columns")
}

/// The visible columns of `table`.
pub fn columns(ui: &Ui, table: NodeId) -> Vec<NodeId> {
    all_columns(ui, table)
        .into_iter()
        .filter(|c| ui.get_bool(*c, p::IS_VISIBLE))
        .collect()
}

/// Every column of `table`, hidden ones included.
fn all_columns(ui: &Ui, table: NodeId) -> Vec<NodeId> {
    match ui.get(table, columns_prop()) {
        Value::List(l) => (0..l.len())
            .filter_map(|i| l.get(i).as_node())
            .filter(|c| ui.exists(*c))
            .collect(),
        _ => Vec::new(),
    }
}

fn columns_key(ui: &Ui, table: NodeId) -> (usize, u64) {
    match ui.get(table, columns_prop()) {
        Value::List(l) => {
            let visible = columns(ui, table).len() as u64;
            (
                Rc::as_ptr(&l) as *const u8 as usize,
                l.version() * 1000 + visible,
            )
        }
        _ => (0, 0),
    }
}

/// The table owning a row, header or cell.
pub fn table_of(ui: &Ui, id: NodeId) -> Option<NodeId> {
    let mut cur = Some(id);
    while let Some(c) = cur {
        if ui.kind(c) == Kind::TableView {
            return Some(c);
        }
        cur = ui.logical_parent(c).or_else(|| ui.parent(c));
    }
    None
}

pub fn update_table(ui: &mut Ui, table: NodeId) -> bool {
    let mut changed = false;
    let header = match ui.template_part(table, "PART_Header") {
        Some(h) => h,
        None => {
            let h = ui.create("TableViewHeader");
            ui.node_mut(h).templated_parent = Some(table);
            ui.set(h, p::NAME, Value::str("PART_Header"));
            ui.add_child(table, h);
            ui.node_mut(table)
                .state
                .parts
                .insert("PART_Header".into(), h);
            changed = true;
            h
        }
    };
    if ui.template_part(table, "PART_ScrollViewer").is_none() {
        let sv = ui.create("ScrollViewer");
        ui.node_mut(sv).templated_parent = Some(table);
        ui.set(sv, p::NAME, Value::str("PART_ScrollViewer"));
        let presenter = ui.create("ItemsPresenter");
        ui.node_mut(presenter).templated_parent = Some(table);
        ui.node_mut(presenter).logical_parent = Some(table);
        ui.set(sv, p::CONTENT, Value::Node(presenter));
        ui.set(sv, p::HORIZONTAL_SCROLL_BAR_VISIBILITY, Value::Int(0));
        ui.add_child(table, sv);
        ui.node_mut(table)
            .state
            .parts
            .insert("PART_ScrollViewer".into(), sv);
        changed = true;
    }
    // Rebuild the header cells when the columns change.
    let key = columns_key(ui, table);
    let st = &ui.node(header).state;
    if (st.items_source_ptr, st.items_version) != key || changed {
        // Header content nodes belong to the columns: take them out of the
        // generated cells first so freeing a cell does not free them.
        for col in all_columns(ui, table) {
            if let Value::Node(h) = ui.get(col, p::HEADER) {
                if ui.exists(h) {
                    ui.detach(h);
                }
            }
        }
        let old: Vec<NodeId> = ui.children(header).to_vec();
        for c in old {
            ui.detach(c);
            // Header content nodes belong to the columns; only free generated wrappers.
            if ui.node(c).state.flag {
                ui.destroy(c);
            }
        }
        let can_resize_all = ui
            .get(table, props::prop("CanUserResizeColumns"))
            .as_bool()
            .unwrap_or(true);
        for (i, col) in columns(ui, table).into_iter().enumerate() {
            let cell = ui.create("ContentPresenter");
            ui.node_mut(cell).state.flag = true;
            ui.add_class(cell, "columnHeader");
            ui.set(cell, p::INDEX, Value::Int(i as i64));
            let header_value = ui.get(col, p::HEADER);
            if let Value::Node(h) = &header_value {
                ui.detach(*h);
                ui.node_mut(*h).logical_parent = Some(cell);
            }
            ui.set(cell, p::CONTENT, header_value);
            let ht = ui.get(col, p::HEADER_TEMPLATE);
            if !ht.is_null() {
                ui.set(cell, p::CONTENT_TEMPLATE, ht);
            }
            ui.set(cell, p::VERTICAL_ALIGNMENT, Value::Int(3));
            ui.add_child(header, cell);
            let resizable = can_resize_all
                && ui
                    .get(col, props::prop("CanUserResize"))
                    .as_bool()
                    .unwrap_or(true);
            let thumb = ui.create("Thumb");
            ui.node_mut(thumb).state.flag = true;
            ui.set(thumb, p::NAME, Value::str("PART_Resizer"));
            ui.set(thumb, p::INDEX, Value::Int(i as i64));
            ui.set(thumb, p::IS_VISIBLE, Value::Bool(resizable));
            ui.set(thumb, p::CURSOR, Value::str("SizeWestEast"));
            ui.add_child(header, thumb);
        }
        let st = &mut ui.node_mut(header).state;
        st.items_source_ptr = key.0;
        st.items_version = key.1;
        changed = true;
    }
    changed
}

/// Creates the cells of a row for the table's columns.
pub fn update_row(ui: &mut Ui, row: NodeId) -> bool {
    let Some(table) = table_of(ui, row) else {
        return false;
    };
    let key = columns_key(ui, table);
    let st = &ui.node(row).state;
    if (st.items_source_ptr, st.items_version) == key && !ui.children(row).is_empty() {
        return false;
    }
    let old: Vec<NodeId> = ui.children(row).to_vec();
    for c in old {
        ui.detach(c);
        ui.destroy(c);
    }
    let item = ui.get(row, p::CONTENT);
    for (i, col) in columns(ui, table).into_iter().enumerate() {
        let cell = ui.create("TableViewCell");
        ui.set(cell, p::INDEX, Value::Int(i as i64));
        ui.set(cell, p::CONTENT, item.clone());
        let t = ui.get(col, props::prop("CellTemplate"));
        if !t.is_null() {
            ui.set(cell, p::CONTENT_TEMPLATE, t);
        } else if let Some(b) = ui.binding_of(col, props::prop("Binding")) {
            // A bound column shows the bound row member as text.
            let text = ui.create("TextBlock");
            ui.set(text, p::DATA_CONTEXT, item.clone());
            ui.set(text, p::VERTICAL_ALIGNMENT, Value::Int(2));
            let mut b = (*b).clone();
            b.source = crate::binding::Source::DataContext;
            ui.set_binding(text, p::TEXT, Rc::new(b));
            ui.set(cell, p::CONTENT, Value::Node(text));
        }
        let ha = ui.get(col, p::HORIZONTAL_CONTENT_ALIGNMENT);
        if !ha.is_null() {
            ui.set(cell, p::HORIZONTAL_CONTENT_ALIGNMENT, ha);
        }
        ui.add_child(row, cell);
    }
    let st = &mut ui.node_mut(row).state;
    st.items_source_ptr = key.0;
    st.items_version = key.1;
    true
}

fn column_length(ui: &Ui, col: NodeId) -> GridLength {
    match ui.get(col, p::WIDTH) {
        Value::Double(d) if d.is_finite() => GridLength::pixel(d),
        Value::Int(i) => GridLength::pixel(i as f64),
        Value::Str(s) => GridLength::parse(&s).unwrap_or(GridLength::star(1.0)),
        _ => GridLength::star(1.0),
    }
}

/// Distributes `width` over the columns; stores the result on the table.
pub fn compute_widths(ui: &mut Ui, table: NodeId, width: f64) -> Vec<f64> {
    let cols = columns(ui, table);
    let mut widths = vec![0.0; cols.len()];
    let mut star_total = 0.0;
    let mut fixed = 0.0;
    for (i, c) in cols.iter().enumerate() {
        let gl = column_length(ui, *c);
        let min = ui.get_f64(*c, p::MIN_WIDTH).max(0.0);
        let max = ui.get_f64(*c, p::MAX_WIDTH);
        let max = if max.is_nan() { f64::INFINITY } else { max };
        match gl.unit {
            GridUnit::Star => star_total += gl.value,
            _ => {
                let w = if gl.unit == GridUnit::Auto {
                    100.0
                } else {
                    gl.value
                };
                widths[i] = w.clamp(min, max.max(min));
                fixed += widths[i];
            }
        }
    }
    let remaining = (width - fixed).max(0.0);
    if star_total > 0.0 {
        for (i, c) in cols.iter().enumerate() {
            let gl = column_length(ui, *c);
            if gl.unit == GridUnit::Star {
                let min = ui.get_f64(*c, p::MIN_WIDTH).max(0.0);
                widths[i] = (remaining * gl.value / star_total).max(min);
            }
        }
    }
    for (i, c) in cols.iter().enumerate() {
        let actual = props::prop("ActualWidth");
        if ui.get(*c, actual).as_f64() != Some(widths[i]) {
            ui.set(*c, actual, Value::Double(widths[i]));
        }
    }
    ui.node_mut(table).state.column_widths = widths.clone();
    widths
}

pub fn column_widths(ui: &Ui, table: NodeId) -> Vec<f64> {
    ui.node(table).state.column_widths.clone()
}

/// Applies a resize drag of column `index` to `new_width`.
pub fn resize_column(ui: &mut Ui, table: NodeId, index: usize, new_width: f64) {
    let cols = columns(ui, table);
    let Some(col) = cols.get(index) else {
        return;
    };
    let min = ui.get_f64(*col, p::MIN_WIDTH).max(0.0);
    let max = ui.get_f64(*col, p::MAX_WIDTH);
    let max = if max.is_nan() { f64::INFINITY } else { max };
    ui.set(
        *col,
        p::WIDTH,
        Value::Double(new_width.clamp(min, max.max(min))),
    );
    ui.invalidate_measure(table);
    let mut stack = vec![table];
    while let Some(n) = stack.pop() {
        if let Some(node) = ui.try_node_mut(n) {
            node.measure_valid = false;
            node.arrange_valid = false;
            stack.extend(node.children.iter().copied());
        }
    }
}
