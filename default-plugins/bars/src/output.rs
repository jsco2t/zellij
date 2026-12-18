#[cfg(not(test))]
pub fn emit(text: &str) {
    print!("{}", text);
}

#[cfg(test)]
thread_local! {
    static EMISSIONS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
    static CAPTURED: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
}

#[cfg(test)]
pub fn emit(text: &str) {
    EMISSIONS.with(|count| count.set(count.get() + 1));
    CAPTURED.with(|captured| captured.borrow_mut().push_str(text));
}

#[cfg(test)]
pub fn take_captured() -> String {
    CAPTURED.with(|captured| std::mem::take(&mut *captured.borrow_mut()))
}

#[cfg(test)]
pub fn take_emissions() -> usize {
    EMISSIONS.with(|count| count.replace(0))
}
