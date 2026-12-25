//! Programs whose parts are compiled by separate commands.

use std::path::Path;
use std::process::Command;

use crate::correctness::OwnedTempRoot;

/// Files that only the reference compiler can compile. `p.Leaf` extends a class of another
/// package, which extends one of its own.
const HIERARCHY: [(&str, &str); 14] = [
    (
        "p/Base.java",
        r#"package p;
public class Base implements Shape {
    static final int NEAR = 5;
    protected int kept = 1;
    int near = 2;
    public Hidden hidden = new Hidden();
    public String m(int a) { return "base " + a; }
    public static Side side() { return new Edge(); }
    public static String s(long a) { return "long"; }
    static String s(int a) { return "int"; }
    public static String take(Hidden a) { return "hidden " + (a == null); }
    public static String take(Object a) { return "object"; }
}
class Hidden { public int x = 7; public String toString() { return "shown"; } }
"#,
    ),
    (
        "p/Shape.java",
        r#"package p;
public interface Shape {
    int SIDES = 4;
    String NAME = "shape";
    String m(int a);
    default long sum(long a, double b, int c) { return a + (long) b + c; }
    static String origin() { return "origin"; }
}
"#,
    ),
    (
        "p/Side.java",
        r#"package p;
public sealed interface Side extends Shape permits Edge {}
final class Edge implements Side {
    public String m(int a) { return "edge " + a; }
    public long sum(long a, double b, int c) { return a - c; }
    public String toString() { return "an edge"; }
}
"#,
    ),
    (
        "q/Middle.java",
        "package q; public class Middle extends p.Base { public String m(int a) { return \"middle \" + a; } }\n",
    ),
    (
        "p/Leaf.java",
        "package p; public class Leaf extends q.Middle {}\n",
    ),
    (
        "p/Nested.java",
        r#"package p;
public class Nested extends Holder {
    public static int Both = 5;
    public static class Both { public static int k = 6; }
    static class Near { static final int K = 12; int own = 13; }
}
abstract class Holder {
    public static class Item {
        public static final int K = 9;
        public int size = 1;
        public Item() {}
        public Item grow() { size += 10; return this; }
        public static class Deep { public static String name() { return "deep"; } }
    }
}
"#,
    ),
    (
        "q/Floor.java",
        r#"package q;
public abstract class Floor<T> extends r.Ground {
    protected Floor(int height) { super(height * 2); }
    public r.Ground top() { return this; }
    protected abstract Object label(T value);
    public String show(T value) { return label(value) + " at " + height + name(); }
    protected static class Part { public int size = 6; public Part() {} }
    public static class Text extends Floor<String> {
        public Text(int height) { super(height); }
        protected Object label(String value) { return "text " + value; }
        public String text(String value) { return show(value); }
    }
}
"#,
    ),
    (
        "p/House.java",
        r#"package p;
public class House {
    protected int number;
    public House(int number) { this.number = number; }
    public class Room {
        protected int size;
        public Room(House other) { size = other.number; }
        public Room(int size, java.util.List<String> names, int more) { this.size = size; }
        protected Room(int size) { this.size = size; }
        public String text() { return number + ":" + size; }
        public class Shelf { public String place() { return "shelf in " + text(); } }
    }
    protected abstract class Door {
        String made = "door " + key(2);
        protected Door(long width) { made += width; }
        protected abstract int key(int turns);
        public String toString() { return made; }
    }
}
"#,
    ),
    (
        "p/Label.java",
        r#"package p;
public interface Label {
    Object label();
    default Object twice() { return label() + "+" + label(); }
}
"#,
    ),
    (
        "p/Badge.java",
        "package p; public interface Badge extends Label { String label(); String get(); }\n",
    ),
    (
        "p/Value.java",
        "package p; public class Value<T> { protected T value; public T get() { return value; } }\n",
    ),
    (
        "p/Step.java",
        r#"package p;
public class Step<X extends Exception> {
    protected String text = "step";
    public String run() throws X { return text; }
}
"#,
    ),
    (
        "p/Calm.java",
        "package p; public class Calm extends Step<IllegalStateException> {}\n",
    ),
    (
        "p/Word.java",
        "package p; public class Word extends Value<String> { public Word() { value = \"word\"; } }\n",
    ),
];

/// A class whose subclass is a class file while the class itself is in the source.
const GROUND: (&str, &str) = (
    "r/Ground.java",
    r#"package r;
public class Ground {
    protected static final int LOW = 3;
    protected int height;
    protected Ground(int height) { this.height = height; }
    public Ground top() { return null; }
    protected String name() { return " ground " + near(); }
    int near() { return 1; }
}
"#,
);

/// Files that both compilers compile.
const PLAIN: [(&str, &str); 6] = [
    (
        "r/Counter.java",
        r#"package r;
public class Counter {
    public static final String LABEL = "count";
    public static final long BIG = 1L << 40;
    public static int made;
    public int value;
    static { System.out.println("Counter is initialized"); }
    public Counter(int value) { this.value = value; made++; }
    public Counter add(int by) { value += by; return this; }
    public static double half(double a) { return a / 2; }
    public static int[] pair(int a) { return new int[] { a, a + 1 }; }
    static int own() { return 8; }
}
"#,
    ),
    (
        "p/Math.java",
        "package p; public class Math { public static int max(int a, int b) { return -1; } }\n",
    ),
    ("Root.java", "class Root { static char letter = 'r'; }\n"),
    (
        "r/Tally.java",
        r#"package r;
public class Tally extends Counter {
    protected int extra = 2;
    protected Tally(int value) { super(value * 2); }
    public Tally add(int by) { super.add(by + extra); return this; }
}
"#,
    ),
    (
        "r/Tree.java",
        r#"package r;
public class Tree {
    public String name;
    public Tree(String name) { this.name = name; }
    public class Leaf {
        public int size;
        public Leaf(int size) { this.size = size; }
        public String text() { return name + size; }
    }
}
"#,
    ),
    GROUND,
];

/// Files that use the others.
const USERS: [(&str, &str); 7] = [
    (
        "Main.java",
        r#"import static r.Counter.half;
import p.*;
import r.Counter;
import static p.Nested.Both;
import static p.Nested.Item;
class Main {
    static int kind(int a) {
        switch (a) { case Leaf.SIDES: return 1; case Leaf.SIDES + 1: return 2; default: return 3; }
    }
    public static void main(String[] args) {
        System.out.println(Counter.LABEL + Counter.BIG);
        Counter counter = new Counter(3).add(4);
        System.out.println(counter.value + " " + Counter.made + " " + half(5));
        System.out.println(Counter.pair(6)[1] + " " + Root.letter);
        Leaf leaf = new Leaf();
        Base base = leaf;
        System.out.println(base.m(1) + " " + Leaf.s(1) + " " + Base.s(1) + " " + Base.take(null));
        Object hidden = leaf.hidden;
        System.out.println(hidden + " " + leaf.NAME + " " + kind(4) + kind(5) + kind(6));
        System.out.println(java.lang.Math.max(1, 2) + " " + p.Inside.all() + " " + r.Near.own() + r.Roof.all() + q.Score.all() + r.Card.all());
        System.out.println(q.Villa.all());
        Nested.Item item = new Item().grow();
        Shape shape = leaf;
        Side side = Base.side();
        System.out.println(shape.m(2) + shape.sum(1L << 40, 2.5, 3) + shape.SIDES + Shape.origin());
        System.out.println(side.m(3) + side.sum(1L << 40, 2.5, 3) + side.NAME + side.toString());
        System.out.println(side.equals(shape) + " " + (side == shape) + (shape instanceof Side));
        System.out.println(((Base) shape).m(5) + (hidden instanceof Shape) + ((Shape) side).m(4));
        System.out.println(item.size + Item.K + p.Nested.Item.Deep.name() + Both + new Both().k + Nested.Both);
    }
}
"#,
    ),
    (
        "p/Inside.java",
        r#"package p;
import static p.Base.NEAR;
public class Inside {
    static final int NEXT = Base.NEAR + 1;
    static int kind(int a) { switch (a) { case NEAR: return 1; case NEXT: return 2; default: return 3; } }
    public static String all() {
        Base base = new Base();
        return base.near + " " + base.kept + " " + new q.Middle().kept + " " + base.hidden.x
            + " " + Base.s(1) + " " + Leaf.s(1) + " " + kind(5) + kind(6) + " " + Math.max(1, 2)
            + " " + Nested.Near.K + new Nested.Near().own + new Holder.Item().size;
    }
}
"#,
    ),
    (
        "r/Roof.java",
        r#"package r;
public class Roof extends q.Floor.Text {
    int own = height + LOW;
    Part part = new Part();
    public Roof(int height) { super(height + 1); }
    public Roof top() { height++; return this; }
    protected String label(String value) { return super.label(value) + "!"; }
    protected String name() { return " roof" + super.name(); }
    int near() { return own; }
    public static String all() {
        Roof roof = new Roof(4);
        Ground ground = roof;
        q.Floor.Text floor = roof;
        int kind = 0;
        switch (roof.own) { case LOW + 10: kind = 5; }
        boolean isTop = ground.top() == floor.top();
        return roof.text("a") + ground.name() + isTop + (ground instanceof Roof) + kind + roof.part.size;
    }
}
"#,
    ),
    (
        "q/Score.java",
        r#"package q;
public class Score extends r.Tally {
    public Score() { super(3); extra = 5; }
    public Score add(int by) { super.add(by); return this; }
    public static String all() {
        r.Counter counter = new Score();
        return " " + counter.add(1).value + new Score().add(2).extra;
    }
}
"#,
    ),
    (
        "r/Card.java",
        r#"package r;
class Plain extends p.Word {
    public String label() { return "plain"; }
    public String twice() { return "two"; }
}
public class Card extends Plain implements p.Badge {
    static String all(p.Label label, p.Badge badge, Plain plain) {
        return " " + label.label() + label.twice() + badge.label() + badge.twice() + badge.get()
            + plain.label() + plain.twice();
    }
    public static String all() {
        Low low = new Low();
        return Walk.all(new Walk()) + all(new Card(), new Card(), new Card()) + all(low, low, low) + all(new Other(), low, low);
    }
}
class Walk extends p.Calm implements Runner {
    static String all(Runner runner) { return runner.run() + new p.Calm().run(); }
}
interface Runner { String run(); }
class Low extends Card {
    public String label() { return "low"; }
}
class Other implements p.Label {
    public String label() { return "other"; }
}
"#,
    ),
    (
        "q/Villa.java",
        r#"package q;
public class Villa extends p.House {
    Villa() { super(8); }
    class Hall extends Room {
        Hall(int size) { super(size * 2); }
        public String text() { return "hall " + super.text() + size + number; }
    }
    static class Tent extends Room {
        Tent(p.House house) { house.super(1); }
    }
    static class Twig extends r.Tree.Leaf {
        Twig(r.Tree tree) { tree.super(4); }
        public String text() { return "twig of " + super.text(); }
    }
    String own(int turn) {
        Door door = new Door(5) { protected int key(int turns) { return turns * 10 + turn; } };
        return new Room(this).text() + " " + new Hall(3).text() + " " + door;
    }
    public static String all() {
        p.House house = new p.House(6);
        r.Tree tree = new r.Tree("oak");
        String text = new Villa().own(1) + " " + new Tent(house).text() + " " + new Twig(tree).text()
            + " " + house.new Room(house).new Shelf().place()
            + " " + new Villa().new Room(7) { public String text() { return "<" + size + super.text() + ">"; } }.text()
            + " " + tree.new Leaf(5).text() + tree.new Leaf(6) { int more = size + 1; }.more;
        return text;
    }
}
"#,
    ),
    (
        "r/Near.java",
        "package r; public class Near { public static int own() { return Counter.own(); } }\n",
    ),
];

fn paths<const N: usize>(files: &[(&'static str, &str); N]) -> [&'static str; N] {
    files.map(|(path, _)| path)
}

/// Run a command in `directory` and return its output if it succeeds without messages.
fn run(directory: &Path, program: &str, arguments: &[&[&str]]) -> Result<String, String> {
    let arguments = arguments.concat();
    let output = Command::new(program)
        .args(&arguments)
        .current_dir(directory)
        .env_remove("CLASSPATH")
        .output()
        .map_err(|error| format!("{program} could not start: {error}"))?;
    if output.status.success() && output.stderr.is_empty() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!(
        "{program} {arguments:?}: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Compile a program in two parts with each compiler, and compare what it prints. Each
/// compiler reads class files of the other one.
pub(super) fn verify_separate_programs(java: &str, njavac: &str) -> Result<(), String> {
    const REFERENCE: &[&str] = &["-m", "jdk.compiler/com.sun.tools.javac.Main", "-proc:none"];
    let temp = OwnedTempRoot::new("separate-programs")?;
    let root = temp.path();
    for (path, source) in [&HIERARCHY[..], &PLAIN, &USERS].concat() {
        let path = root.join(path);
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, source))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    run(
        root,
        java,
        &[
            REFERENCE,
            &["-d", "reference"],
            &paths(&HIERARCHY),
            &paths(&PLAIN),
        ],
    )?;
    run(root, njavac, &[&["-d", "candidate"], &paths(&PLAIN)])?;

    // The class files of the reference compiler are in an archive that another one names.
    let write = std::fs::write(root.join("manifest"), "Class-Path: reference.jar\n");
    write.map_err(|error| format!("cannot write the manifest: {error}"))?;
    let jar = &["-m", "jdk.jartool/sun.tools.jar.Main", "--create", "--file"];
    run(
        root,
        java,
        &[jar, &["reference.jar", "-C", "reference", "."]],
    )?;
    let options = &["main.jar", "--manifest", "manifest", "-C", "candidate", "."];
    run(root, java, &[jar, options])?;

    let class_path = "main.jar";
    // The reference compiler would also look for sources in the current directory.
    let options = &["-implicit:none", "-sourcepath", "none", "-cp", class_path];
    run(
        root,
        java,
        &[
            REFERENCE,
            options,
            &["-d", "reference-users"],
            &paths(&USERS),
            &[GROUND.0],
        ],
    )?;
    let users = &["-cp", class_path, "-d", "candidate-users"];
    run(root, njavac, &[users, &paths(&USERS), &[GROUND.0]])?;

    let execute = |class_path| {
        let options = &["-Xverify:all", "-cp", class_path, "Main"];
        run(root, java, &[options])
    };
    let expected = execute("reference-users:main.jar")?;
    let found = execute("candidate-users:main.jar")?;
    if found != expected {
        return Err(format!(
            "a program of two parts printed {found:?} instead of {expected:?}"
        ));
    }
    Ok(())
}
