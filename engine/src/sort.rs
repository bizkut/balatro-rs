/// `table.sort` of LuaJIT, which is not stable: equal items end up in the same places as in the Lua engine, so both
/// choose the same one of equally good plays. `before` may be inconsistent.
pub(crate) fn lua_sort<T: Copy>(items: &mut [T], mut before: impl FnMut(&T, &T) -> bool) {
    if !items.is_empty() {
        sort(items, 0, items.len() - 1, &mut before);
    }
}

fn sort<T: Copy>(
    a: &mut [T],
    mut low: usize,
    mut up: usize,
    before: &mut impl FnMut(&T, &T) -> bool,
) {
    while low < up {
        if before(&a[up], &a[low]) {
            a.swap(low, up);
        }
        if up - low == 1 {
            return;
        }
        let middle = (low + up) / 2;
        if before(&a[middle], &a[low]) {
            a.swap(middle, low);
        } else if before(&a[up], &a[middle]) {
            a.swap(middle, up);
        }
        if up - low == 2 {
            return;
        }
        let pivot = a[middle];
        a.swap(middle, up - 1);
        let (mut i, mut j) = (low, up - 1);
        loop {
            i += 1;
            while i < up && before(&a[i], &pivot) {
                i += 1;
            }
            j -= 1;
            while j > low && before(&pivot, &a[j]) {
                j -= 1;
            }
            if j < i {
                break;
            }
            a.swap(i, j);
        }
        a.swap(up - 1, i);
        // The smaller part first, the loop goes on with the bigger one.
        if i - low < up - i {
            if i > low {
                sort(a, low, i - 1, before);
            }
            low = i + 1;
        } else {
            sort(a, i + 1, up, before);
            if i == low {
                return;
            }
            up = i - 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::lua_sort;

    #[test]
    fn sorts_and_survives_inconsistent_orders() {
        let mut x = 1u32;
        for n in 0..60 {
            let mut list: Vec<u32> = (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    x >> 28
                })
                .collect();
            let mut sorted = list.clone();
            sorted.sort_unstable();
            for before in [|_: &u32, _: &u32| true, |_: &u32, _: &u32| false] {
                let mut list = list.clone();
                lua_sort(&mut list, before);
                list.sort_unstable();
                assert_eq!(list, sorted, "no item gets lost");
            }
            lua_sort(&mut list, |a, b| a < b);
            assert_eq!(list, sorted);
        }
    }

    #[test]
    fn leaves_equal_items_where_lua_does() {
        let mut list: Vec<(u32, u32)> = [3, 1, 3, 2, 1, 3, 2, 2, 1, 3, 1, 2]
            .into_iter()
            .zip(1..)
            .collect();
        lua_sort(&mut list, |a, b| a.0 > b.0);
        let tags: Vec<u32> = list.iter().map(|x| x.1).collect();
        // Printed by Lua 5.1, whose algorithm LuaJIT uses.
        assert_eq!(tags, [1, 10, 3, 6, 12, 4, 7, 8, 9, 11, 2, 5]);
    }
}
