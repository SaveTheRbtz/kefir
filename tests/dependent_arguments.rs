use kefir::{Outcome, Run};
use std::io::Cursor;

// With D : Type, F : D → Type, elem : (x : D) → F x and P : Prop,
// combine : (x : D) → F x → P distinguishes two locals of the same type.
const INPUT: &str = r#"{"meta":{"exporter":{"name":"test","version":"1"},"format":{"version":"3.1.0"},"lean":{"version":"test","githash":"0000000000000000000000000000000000000000"}}}
{"in":1,"str":{"pre":0,"str":"D"}}
{"in":2,"str":{"pre":0,"str":"F"}}
{"in":3,"str":{"pre":0,"str":"elem"}}
{"in":4,"str":{"pre":0,"str":"combine"}}
{"in":5,"str":{"pre":0,"str":"P"}}
{"in":6,"str":{"pre":0,"str":"result"}}
{"il":1,"succ":0}
{"ie":0,"sort":1}
{"ie":1,"sort":0}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":1,"type":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":5,"type":1}}
{"ie":2,"const":{"name":1,"us":[]}}
{"ie":3,"const":{"name":5,"us":[]}}
{"ie":4,"bvar":0}
{"ie":5,"bvar":1}
{"ie":6,"forallE":{"binderInfo":"default","name":0,"type":2,"body":0}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":2,"type":6}}
{"ie":7,"const":{"name":2,"us":[]}}
{"ie":8,"app":{"fn":7,"arg":4}}
{"ie":9,"forallE":{"binderInfo":"default","name":0,"type":2,"body":8}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":3,"type":9}}
{"ie":10,"const":{"name":3,"us":[]}}
{"ie":11,"forallE":{"binderInfo":"default","name":0,"type":8,"body":3}}
{"ie":12,"forallE":{"binderInfo":"default","name":0,"type":2,"body":11}}
{"axiom":{"isUnsafe":false,"levelParams":[],"name":4,"type":12}}
{"ie":13,"const":{"name":4,"us":[]}}
{"ie":14,"app":{"fn":13,"arg":5}}
{"ie":15,"app":{"fn":10,"arg":INDEX}}
{"ie":16,"app":{"fn":14,"arg":15}}
{"ie":17,"lam":{"binderInfo":"default","name":0,"type":2,"body":16}}
{"ie":18,"lam":{"binderInfo":"default","name":0,"type":2,"body":17}}
{"ie":19,"forallE":{"binderInfo":"default","name":0,"type":2,"body":3}}
{"ie":20,"forallE":{"binderInfo":"default","name":0,"type":2,"body":19}}
{"thm":{"all":[6],"levelParams":[],"name":6,"type":20,"value":18}}
"#;

#[test]
fn dependent_argument_uses_the_checked_bound_variable() {
    for (index, expected) in [("5", Outcome::Accept), ("4", Outcome::Reject)] {
        let input = INPUT.replace("INDEX", index);
        let mut report = Vec::new();
        let result = Run::new(false).check(&mut Cursor::new(input), &mut report);
        assert_eq!(result, expected, "{}", String::from_utf8_lossy(&report));
    }
}
