use super::*;

fn entry(id: u32, op: Operation) -> Resident {
    Resident {
        id,
        next: 0,
        prev: 0,
        bytes: 112,
        recipe: Recipe {
            op,
            left: NONE,
            right: NONE,
        },
    }
}

#[test]
fn victim_order_matches_an_exhaustive_lru_search() {
    let mut b = Budget::new();
    let mut store = Store::default();
    let mut reserved = 0;
    let mut order = Vec::new();
    let mut state = 1u32;
    let mut random = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state >> 8
    };
    for id in 0..2048 {
        let op = if id < 32 || random() % 4 == 0 {
            Operation::Pow
        } else {
            Operation::Mul
        };
        let e = entry(id, op);
        let power = if op == Operation::Pow { e.bytes } else { 0 };
        if id >= 32 {
            let rank = random() as usize % order.len();
            let at = order.remove(rank);
            store.touch(at);
            order.push(at);
            let pin = store.entries[order[random() as usize % 3] as usize].id;
            let powers = order
                .iter()
                .filter(|&&i| store.entries[i as usize].recipe.op == Operation::Pow)
                .count();
            let prefer = powers + usize::from(power != 0) <= PREFERRED_POWER_SLOTS as usize;
            let mut eligible = order
                .iter()
                .copied()
                .filter(|&i| store.entries[i as usize].id != pin);
            let expected = eligible
                .clone()
                .find(|&i| !prefer || store.entries[i as usize].recipe.op != Operation::Pow)
                .unwrap_or_else(|| eligible.next().unwrap());
            let old = store.entries[expected as usize];
            assert_eq!(
                store.victim(pin, power, &mut b).unwrap().unwrap().id,
                old.id
            );
            order.retain(|&i| i != expected);
        }
        let index = store.push(e, &mut b, &mut reserved).unwrap();
        order.push(index);
        assert_eq!(store.len as usize, order.len());
        assert_eq!(store.entries.len(), order.len());
        assert_eq!(store.bytes, 112 * order.len() as u64);
        assert_eq!(store.power_bytes, 112 * u64::from(store.powers));
        let mut prev = store.newest;
        for &i in &order {
            assert_eq!(store.entries[prev as usize].next, i);
            assert_eq!(store.entries[i as usize].prev, prev);
            prev = i;
        }
    }
}

#[test]
fn an_unpinned_power_is_still_evictable() {
    let mut b = Budget::new();
    let mut count = 0;
    let mut store = Store::default();
    store
        .push(entry(0, Operation::Pow), &mut b, &mut count)
        .unwrap();
    store
        .push(entry(1, Operation::Mul), &mut b, &mut count)
        .unwrap();
    assert_eq!(store.victim(1, 0, &mut b).unwrap().unwrap().id, 0);
    assert!(store.victim(1, 0, &mut b).unwrap().is_none());
    assert_eq!(store.victim(NONE, 0, &mut b).unwrap().unwrap().id, 1);
    assert_eq!(store.len, 0);
    assert_eq!(store.bytes, 0);
    // Cross the preferred byte threshold with the incoming power.
    store
        .push(entry(2, Operation::Pow), &mut b, &mut count)
        .unwrap();
    store
        .push(entry(3, Operation::Mul), &mut b, &mut count)
        .unwrap();
    assert_eq!(
        store
            .victim(NONE, PREFERRED_POWER_BYTES, &mut b)
            .unwrap()
            .unwrap()
            .id,
        2
    );
}

#[test]
fn literals_without_a_recipe_are_never_relinked() {
    with_product(|k, recipe| {
        let value = computed_nat(
            recipe.op,
            &NatLit::Small(u64::MAX),
            &NatLit::Small(2),
            k.b,
            &mut k.reserved,
            false,
        )
        .unwrap();
        let id = k.graph.nats.len() as u32;
        k.store_nat(value).unwrap();
        k.observe_natural(id, NONE).unwrap();
        assert!(k.natural_store.is_empty());
    });
}
fn with_product(test: impl FnOnce(&mut Kernel<'_, '_, '_>, Recipe)) {
    let mut b = Budget::new();
    let env = Environment::default();
    let names = Names::new(&mut b).unwrap();
    let mut levels = Levels::new(&mut b).unwrap();
    let exprs = Expressions::default();
    let mut lane = Lane::default();
    let scope = Scope {
        formation: None,
        parameters: &[],
        before: 0,
        mode: Mode::Safe,
        expression_end: 0,
        level_end: levels.len(),
    };
    let mut k = Kernel::new_in(&env, &names, &exprs, &mut levels, &mut b, &scope, &mut lane);
    k.init().unwrap();
    let left = k.graph.nats.len() as u32;
    k.store_nat(NatLit::Small(u64::MAX)).unwrap();
    k.store_nat(NatLit::Small(2)).unwrap();
    let recipe = Recipe {
        op: Operation::Mul,
        left,
        right: left + 1,
    };
    test(&mut k, recipe);
}

fn with_wide_product(test: impl FnOnce(&mut Kernel<'_, '_, '_>, Recipe)) {
    with_product(|k, mut product| {
        product.left = k.graph.nats.len() as u32;
        let wide = parse_nat(&[b'9'; 640], k.b, &mut k.reserved).unwrap();
        k.store_nat(wide).unwrap();
        test(k, product);
    });
}

#[test]
fn compact_products_outlive_the_replay_depth_and_stay_with_the_graph() {
    with_product(|k, mut product| {
        for _ in 0..64 {
            let next = k.graph.nats.len() as u32;
            k.product_id(product).unwrap();
            product.left = next;
        }
        k.observe_natural(product.left, NONE).unwrap();
        assert!(k.natural_store.is_empty());
        let want = parse_nat(
            b"340282366920938463444927863358058659840",
            k.b,
            &mut k.reserved,
        )
        .unwrap();
        assert!(
            compare_naturals(&k.graph.nats[product.left as usize], &want, k.b)
                .unwrap()
                .is_eq()
        );
    });
}

#[test]
fn early_results_of_a_long_chain_do_not_need_deep_replay() {
    with_wide_product(|k, mut product| {
        let first = k.graph.nats.len() as u32;
        for _ in 0..513 {
            let next = k.graph.nats.len() as u32;
            k.product_id(product).unwrap();
            product.left = next;
        }
        // A 256-entry cache used to evict both operands, leaving more
        // than 32 dependent products to reconstruct even the smaller one.
        let x = first + 63;
        k.observe_pair(x, x + 1).unwrap();
        assert_eq!(k.natural_store.len, 513);
        assert!(
            compare_naturals(
                &k.graph.nats[x as usize],
                &k.graph.nats[x as usize + 1],
                k.b
            )
            .unwrap()
            .is_lt()
        );
    });
}

#[test]
fn oversized_pair_stays_available_until_next_admission() {
    with_wide_product(|k, recipe| {
        let x = k.graph.nats.len() as u32;
        k.product_id(recipe).unwrap();
        // Model a single oversized result by increasing its reservation.
        // A second equal product evicts it. Replaying it later has real size.
        k.b.reserve(BYTES).unwrap();
        k.reserved += BYTES;
        k.natural_store.entries[0].bytes += BYTES;
        k.natural_store.bytes += BYTES;
        k.product_id(recipe).unwrap();
        assert!(matches!(k.graph.nats[x as usize], NatLit::Evicted(_)));
        let y = x + 1;
        // The other operand is also oversized. It must stay live during replay.
        k.b.reserve(BYTES).unwrap();
        k.reserved += BYTES;
        k.natural_store.entries[0].bytes += BYTES;
        k.natural_store.bytes += BYTES;
        k.observe_pair(y, x).unwrap();
        assert!(
            compare_naturals(&k.graph.nats[x as usize], &k.graph.nats[y as usize], k.b)
                .unwrap()
                .is_eq()
        );
        assert_eq!(k.natural_store.len, 2);
        k.product_id(recipe).unwrap();
        assert!(matches!(k.graph.nats[y as usize], NatLit::Evicted(_)));
        assert!(k.natural_store.bytes < BYTES);
    });
}

#[test]
fn only_products_above_the_scalar_boundary_need_recipes() {
    with_product(|k, mut product| {
        // The first product is 2^2015, the next 2^2016.
        let start = computed_nat(
            Operation::ShiftLeft,
            &NatLit::Small(1),
            &NatLit::Small(2014),
            k.b,
            &mut k.reserved,
            false,
        )
        .unwrap();
        product.left = k.graph.nats.len() as u32;
        k.store_nat(start).unwrap();
        for (op, resident) in [
            (Operation::Mul, true),
            (Operation::Mul, false),
            (Operation::Div, true),
        ] {
            let result = k.graph.nats.len() as u32;
            product.op = op;
            k.product_id(product).unwrap();
            let NatLit::Computed(_, slot) = k.graph.nats[result as usize] else {
                panic!()
            };
            assert_eq!(slot == NONE, resident);
            product.left = result;
        }
        assert_eq!(k.natural_store.len, 1);
    });
}
