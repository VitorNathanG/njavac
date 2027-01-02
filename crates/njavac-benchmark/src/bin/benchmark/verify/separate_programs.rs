//! Programs whose parts are compiled by separate commands.

use std::path::Path;
use std::process::Command;

use crate::correctness::OwnedTempRoot;

/// Files that only the reference compiler can compile. `p.Leaf` extends a class of another
/// package, which extends one of its own.
const HIERARCHY: [(&str, &str); 17] = [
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
    (
        "s/Cell.java",
        r#"package s;
@SuppressWarnings("unchecked")
public class Cell<T> {
    public T value;
    public T[] values;
    public T get() { return value; }
    protected T held;
    protected T kept() { return value; }
    public T of(Cell<?> other) { return value; }
    public String put(T value) { return "put " + (value == null ? "null" : value.getClass().getSimpleName()); }
    public String pick(T value) { return "own"; }
    public String pick(java.io.Serializable value) { return "wide"; }
    public String all(T... values) { return values == null ? "null" : values.getClass().getSimpleName() + values.length; }
    protected String near(int first, T... values) { return values.getClass().getSimpleName() + values.length; }
    // The value need not have the type `T`.
    public Cell<T> fill(Object value) {
        this.value = (T) value;
        this.held = (T) value;
        this.values = (T[]) new Object[] { value };
        return this;
    }
}
"#,
    ),
    (
        "s/Cells.java",
        r#"package s;
public class Cells {
    public static class Text extends Cell<String> {}
    public static class Texts extends Cell<String[]> {}
    public static class Chars extends Cell<CharSequence> {}
    public static class Job extends Cell<Runnable> {}
    public static class Count extends Cell<Integer> {}
    public static class Size extends Cell<Number> {}
    public static class Fault extends Cell<RuntimeException> {}
    public static class Gate extends Cell<Door> {}
    public static class Door implements AutoCloseable {
        public class Key { public String toString() { return "key"; } }
        public void close() { System.out.print("closed "); }
        public String toString() { return "door"; }
    }
    public interface Marked { default String mark() { return "mark "; } }
    public static class Left extends Cell<String> implements Marked {}
    public static class Right extends Cell<Integer> implements Marked { public String mark() { return "right "; } }
    public static class Two<A, B> { public A first; public B second; }
    public static class Turned<A, B> extends Two<B, A> {}
    public static class Pair extends Turned<String, Integer> {}
    public static class Listed<T> extends Cell<java.util.List<T>> {}
    public static class Kept<T> extends Cell<T> {}
    // Of two methods with one signature for `String`, one is concrete.
    public static abstract class Exact<T> {
        public abstract String m(T value);
        public String m(String value) { return "exact"; }
    }
    public static abstract class Generic<T> {
        public String m(T value) { return "generic"; }
        public abstract String m(String value);
    }
    public interface Any { Cell<?> cell(); }
    public interface One { Cell<String> cell(); }
    public interface AnyOne extends Any, One {}
    public interface OneAny extends One, Any {}
    @SuppressWarnings("rawtypes")
    public interface Bare { Kept cell(); }
    // The raw result is the only one that converts to the other.
    public interface OneBare extends One, Bare {}
    public static class Step<X extends Exception> implements AutoCloseable {
        private final X failure;
        public Step(X failure) { this.failure = failure; }
        public String run(java.util.List<?> list) throws X {
            if (list != null) throw failure;
            return "ran ";
        }
        public void close() throws X { }
    }
    public static class Outer<T> { public class In { public Cell<String> own = new Cell<String>().fill("in"); }
        // The first constructor is the better one for `Outer<String>`, and the second for the raw type.
        public class Made {
            public final String by;
            public Made(T value) { by = "variable "; }
            public Made(CharSequence value) { by = "text "; }
        }
    }
    public static class Num<T extends Number> { }
    @SuppressWarnings("rawtypes")
    public static class RawOuter extends Outer {}
    public static class TextOuter extends Outer<String> {}
    @SuppressWarnings({"unchecked", "rawtypes"})
    public static class Of {
        public Cell<String> text = new Cell<>();
        public Cell<Integer> count = new Cell<>();
        public final Step<RuntimeException> quiet = new Step<>(new RuntimeException("quiet "));
        public final Step<java.io.IOException> loud = new Step<>(new java.io.IOException("loud "));
        public Cell<Cell<String>> nested = new Cell<>();
        public Turned<String, Integer> pair = new Turned<>();
        public Listed<String> listed = new Listed<>();
        public Outer<String>.In in = new Outer<String>().new In();
        public Exact<String> exact = new Exact<>() { public String m(String value) { return "exact " + value; } };
        public Generic<String> generic = new Generic<>() { public String m(String value) { return "generic " + value; } };
        public AnyOne anyOne = () -> text;
        public OneAny oneAny = () -> text;
        public Kept<String> kept = new Kept<>();
        public OneBare oneBare = () -> kept;
        public java.util.List<Integer> numbers = new java.util.ArrayList<>(java.util.List.of(5, 6, 7));
        public java.util.Map<String, java.util.List<Integer>> map = new java.util.TreeMap<>(java.util.Map.of("k", numbers));
        public java.util.List<Num<?>> bounded = new java.util.ArrayList<>();
        public Num<?>[] array = { };
        public java.util.Comparator<Num<? extends Number>> order = (a, b) -> 0;
        public Of(Object value) {
            text.fill(value);
            count.fill(value);
            nested.fill(text);
            kept.fill(value);
            listed.fill(new java.util.ArrayList<>(java.util.Arrays.asList(value)));
            pair.first = 1;
            pair.second = "second";
        }
        public Cell<String>[] cells() { return new Cell[] { text }; }
        public Cell<String> same(Cell<?> cell) { return text; }
        public Cell<String> typed(Cell<String> cell) { return text; }
        public String bound(java.util.List<? extends Num<? extends Number>> l) { return "bounded "; }
        public String bound(Num<? extends Number>[] a) { return "array "; }
        public String bound(java.util.Comparator<? super Num<?>> c) { return "order "; }
        public String bound(Object o) { return "object "; }
        public String kind(Object value) { return "object "; }
        public String kind(java.util.List<Integer> list) { return "numbers "; }
        public String kind(java.util.Collection<? extends CharSequence> texts) { return "texts "; }
        public String sum(java.util.List<Integer>... lists) { return "lists " + lists.length; }
    }
}
"#,
    ),
    (
        "s/Open.java",
        r#"package s;
import java.util.*;
@SuppressWarnings("unchecked")
public class Open {
    public interface Named { default String name() { return "named "; } }
    public static class Person implements Named {
        public String greet() { return "hello "; }
    }
    public static class Plain { public String plain() { return "plain "; } }
    public static class Both extends Plain implements Named {}
    public static class Box<T> {
        public T value;
        Box(Object value) { this.value = (T) value; }
        public T get() { return value; }
        public List<T> list() { return new ArrayList<>(Arrays.asList(value)); }
        public Box<? super T> above() { return this; }
        public Map<T, List<T>> map() { return new HashMap<>(Map.of(value, list())); }
        public String into(Collection<? super T> target) { target.add(value); return "into " + target; }
        public String from(Collection<? extends T> source) { return "from " + source; }
        public String from(Object source) { return "object " + source; }
    }
    public static class Of<T extends Named> extends Box<T> {
        Of(Object value) { super(value); }
        public T own() { return value; }
    }
    public static class Sum<T extends Number & Comparable<T>> extends Box<T> {
        Sum(Object value) { super(value); }
        public T own() { return value; }
    }
    public static class Failing<X extends Exception> {
        private final X exception;
        Failing(X exception) { this.exception = exception; }
        public void run() throws X { throw exception; }
    }
    public final Box<? extends Integer> number;
    public final Box<? extends String> text;
    public final Box<? extends Boolean> flag;
    public final Box<? super Integer> above = new Box<Number>(8);
    public final Box<?> any;
    public final Of<? extends Person> person = new Of<>(new Person());
    public final Of<? extends Plain> plain = new Of<Both>(new Both());
    public final Of<?> named = new Of<>(new Person());
    public final Sum<?> sum = new Sum<>(2.5);
    public final Failing<? extends java.io.IOException> failing = new Failing<>(new java.io.IOException("failed "));
    public final List<Integer> integers = new ArrayList<>(List.of(1));
    public final List<Number> numbers = new ArrayList<>(List.of(2));
    public Open(Object value) {
        number = new Box<>(value);
        text = new Box<>(value);
        flag = new Box<>(value);
        any = new Box<>(value);
    }
    public static String over(List<? extends Number> list) { return "numbers "; }
    public static String over(Object value) { return "object "; }
    public static String below(List<? super Integer> list) { return "above "; }
    public static String below(Object value) { return "object "; }
    public static String nested(Map<? extends Integer, ? extends List<? extends Integer>> map) { return "nested "; }
    public static String nested(Object value) { return "object "; }
}
"#,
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
const PLAIN: [(&str, &str); 7] = [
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
    (
        "r/Names.java",
        r#"package r;
import java.util.*;
public class Names {
    public List<Integer> sizes = new ArrayList();
    public Names(Map<String, ? super Integer> sink) { sink.put("made", 1); sizes.add(3); }
    public List<String> texts() { List<String> a = new ArrayList(); a.add("text"); return a; }
    public static Integer kind(Collection<Integer> a) { return 4; }
    public static String kind(List<String> a) { return "strings"; }
}
"#,
    ),
    GROUND,
];

/// Files that use the others.
const USERS: [(&str, &str); 10] = [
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
        r.Names names = new r.Names(new java.util.HashMap());
        System.out.println(r.Names.kind(names.sizes).intValue() + r.Names.kind(names.texts()).length() + names.sizes.get(0).intValue());
        System.out.println(Contents.all());
        System.out.println(Values.all());
        System.out.println(Captures.all());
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
    (
        "Contents.java",
        r#"import s.Cells.*;
class Contents extends Text {
    static Runnable job;
    static String trace = "";
    static Object made(Object o) { return o; }
    static String over(Object o) { return "object"; }
    static String over(String o) { return "text"; }
    static void run(Runnable r) {}
    static void many(Runnable... r) {}
    static void any(Object... o) {}
    static int next() { trace += "next "; return 0; }
    static void two(String a, int b) {}
    static Runnable result(Job j) { return j.get(); }
    static class Task implements Runnable {
        public void run() {}
        public String toString() { return "task"; }
    }
    static class Lock extends Door.Key { Lock(Gate g) { g.value.super(); } }
    class Inner { int length() { return kept().length() + Contents.this.value.length() + Contents.super.get().length() + held.length(); } }
    int length() { return get().length() + value.length() + super.kept().length() + new Inner().length(); }

    static String use(int kind, Object wrong) throws Throwable {
        boolean c = kind >= 0;
        Text t = new Text(); t.fill(wrong);
        Chars q = new Chars(); q.fill(wrong);
        Job j = new Job(); j.fill(wrong);
        Count n = new Count(); n.fill(wrong);
        Size z = new Size(); z.fill(wrong);
        Fault f = new Fault(); f.fill(wrong);
        Gate g = new Gate(); g.fill(wrong);
        String s = "s";
        switch (kind) {
            case 0: return "" + t.get().hashCode();
            case 1: return "" + (t.value).length();
            case 2: Runnable a = j.get(); return "kept";
            case 3: job = j.get(); return "kept";
            case 4: Runnable[] b = new Runnable[1]; b[0] = j.value; return "kept";
            case 5: Runnable[] d = {(j.get())}; return "kept";
            case 6: run(j.get()); return "kept";
            case 7: many(j.get(), null); return "kept";
            case 8: return "" + (result(j) == null);
            case 9: j.get().run(); return "run";
            case 10: return over(t.get()) + over(j.get());
            case 11: return "a" + t.get();
            case 12: int i = n.get(); return "" + i;
            case 13: synchronized (t.get()) { return "held"; }
            case 14: Object e = (Runnable) j.get(); return "cast";
            case 15: s += t.value; return s;
            case 16: return t.get().valueOf(1);
            case 17: n.value++; return "" + n.value;
            case 18: return "" + (n.value++).intValue();
            case 19: n.value += 1; return "" + n.value;
            case 20: if (n.get() > 1) return "more"; return "less";
            case 21: throw f.get();
            case 22: switch (t.get()) { case "x": return "x"; default: return "other"; }
            case 23: try (Door o = g.get()) { return "open"; }
            case 24: return "" + (g.get().new Key() != null);
            case 25: return "" + (new Lock(g) != null);
            case 26: t.value = c ? t.get() : "x"; return "kept";
            case 27: two(t.get(), next()); return "two";
            case 28: String m = (t.value = t.get()); return "kept";
            case 29: return "" + (c ? t.get() : "x");
            case 30: return "" + ((c ? j.get() : null) == null);
            case 31: Object h = t.values[0]; return "kept";
            case 32: return "" + t.values.length;
            case 33: t.values[0] = null; return "kept";
            case 34: return "" + t.of(j).length();
            case 35: Object o1 = t.get(); return "kept";
            case 36: t.get(); return "kept";
            case 37: return "" + (t.get() == null) + (t.get() instanceof String);
            case 38: return "a" + (made(j.get()) == wrong);
            case 39: return "a" + n.get();
            case 40: t.value += "b"; return "" + (made(t.value) == wrong);
            case 41: q.value += "b"; return "" + (made(q.value) == wrong);
            case 42: Object o2 = c ? t.get() : "x"; return "kept";
            case 43: Object o3 = (Object) t.get(); return "kept";
            case 44: j.value = j.get(); return "kept";
            case 45: Object o4 = (t.value = t.get()); return "kept";
            case 46: Object o5 = j.values; return "kept";
            case 47: any(t.get(), 1); return "kept";
            case 48: Object o6 = (Comparable) z.get(); return "kept";
            case 49: return "" + (int) z.get();
            case 50: try (AutoCloseable o = g.get()) { return "open"; }
            case 51: return "" + new Contents().filled(wrong).length();
            case 52: Object o7 = c ? t.get() : 1; return "kept";
            case 53: assert t.get() == null : t.get(); return "kept";
            case 54: return "" + (int) java.lang.invoke.MethodHandles.lookup().findVirtual(String.class, "length", java.lang.invoke.MethodType.methodType(int.class)).invokeExact(t.get());
            case 55: return "" + new Text() { int size() { return kept().length() + held.length(); } Text filled(Object o) { fill(o); return this; } public String toString() { return "" + size(); } }.filled(wrong);
            case 56: return "" + java.util.stream.IntStream.range(0, 4).unordered().sum();
            case 57: return t.put(t.get());
            case 58: return j.put(j.value);
            case 59: return n.put(n.get()) + n.put(n.value + 1);
            case 60: return t.pick(t.get());
            case 61: return t.all(t.get()) + t.all(t.get(), "x");
            case 62: return j.all(j.get(), null);
            case 63: return t.all(t.values);
            case 64: return t.put(c ? t.get() : "x");
            default: return null;
        }
    }
    static class Called extends Text {
        class Inner { String all() { return near(1, "a", "b") + Called.super.near(2) + Called.this.near(3, "c"); } }
        String some() { return super.all("a") + all() + super.put("a") + new Inner().all(); }
        static String all(Text t, Texts u, Count n, Size z, boolean c) {
            return t.all() + t.all("a", null) + t.all((String) null) + t.all((String[]) null) + t.all(new String[3])
                + u.all(new String[2]) + u.all(new String[1], null) + u.all(new String[4][]) + u.put(new String[0])
                + n.all(1, 2) + n.put(c ? 1 : 2) + z.all(1, 2.5) + z.put('a' + 1L)
                + t.pick("a") + t.pick(new StringBuilder()) + new Called().some()
                + java.util.concurrent.TimeUnit.DAYS.compareTo(java.util.concurrent.TimeUnit.HOURS)
                + Thread.State.NEW.compareTo(Thread.State.BLOCKED);
        }
    }
    Contents filled(Object wrong) { fill(wrong); return this; }

    static String all() {
        Pair p = new Pair();
        p.first = 4;
        p.second = "second";
        String text = p.first + 1 + p.second.length() + over(p.second) + over(p.first)
            + Called.all(new Text(), new Texts(), new Count(), new Size(), p.first > 0);
        Object[] values = {"x", 7, new RuntimeException("fault"), new Door(), new Task(), new StringBuilder("sb")};
        for (int k = 0; ; k++) {
            text += "\n" + k;
            for (int v = 0; v < values.length; v++) {
                trace = "";
                String found;
                try { found = use(k, values[v]); if (found == null) return text; }
                catch (Throwable e) { found = e instanceof ClassCastException ? "CCE" : "" + e.getMessage(); }
                text += " " + trace + found;
            }
        }
    }
}
"#,
    ),
    (
        "Values.java",
        r#"import s.Cells.*;
class Values {
    static String over(Object o) { return "object "; }
    static String over(String o) { return "text "; }
    static String over(Integer o) { return "count "; }
    static String take(Outer.In o) { return "inner "; }
    static String take(Object o) { return "object "; }
    static String use(int kind, Object wrong) {
        boolean c = kind >= 0;
        Of of = new Of(wrong);
        switch (kind) {
            case 0: return over(of.text.get()) + over(of.text.value);
            case 1: return "" + of.text.get().length();
            case 2: Object o = of.text.get(); return "kept";
            case 3: return "" + (of.count.get() + 1);
            case 4: of.count.value++; return "" + of.count.value;
            case 5: of.text.value += "b"; return of.text.value;
            case 6: return over(of.nested.get().get());
            case 7: Object n = of.nested.get().get(); return "kept";
            case 8: return "" + of.cells()[0].get().length();
            case 9: return over(of.listed.get().get(0));
            case 10: return "" + (c ? of.text : of.nested.get()).get().length();
            case 11: return of.text.put(of.text.get()) + of.text.pick("a") + of.text.all("a", "b");
            case 12: return over(of.same(of.count).get());
            case 13: return "" + (of.text.get() == null) + (of.count.get() == null);
            case 14: return "" + of.anyOne.cell().get().length() + of.oneAny.cell().get().length();
            default: return null;
        }
    }
    static String steps(Of of) {
        String text = of.quiet.run(null);
        try (of.quiet) { text += of.loud.run(new java.util.ArrayList()); }
        catch (java.io.IOException e) { text += e.getMessage(); }
        try { return text + of.quiet.run(new java.util.ArrayList()); }
        catch (RuntimeException e) { return text + e.getMessage(); }
    }
    static String all() {
        Of of = new Of("x");
        String text = steps(of) + of.exact.m("a") + of.generic.m("a") + over(of.pair.first) + over(of.pair.second)
            + over(of.in.own.get()) + of.in.own.get().length()
            + over(new Outer().new In().own.get()) + take(of.in) + take(new TextOuter().new In())
            + over(of.oneBare.cell().get()) + new Outer().new Made("x").by + new RawOuter().new Made("x").by
            + of.numbers.remove(0) + of.numbers.contains(7) + of.numbers.add(9) + (of.numbers.get(0) + 1)
            + of.map.get("k").get(1) + of.map.keySet().iterator().next().length()
            + of.map.entrySet().iterator().next().getValue().size() + of.map.containsKey("z") + of.map.size()
            + of.map.put("n", of.numbers) + of.map.put("raw", new java.util.ArrayList()) + of.map.size()
            + of.numbers.addAll(of.numbers) + of.numbers.addAll(new java.util.ArrayList()) + of.numbers.size()
            + of.kind(of.numbers) + of.kind(of.map.keySet()) + of.kind(of.map) + of.kind(of.listed.get())
            + of.sum(of.numbers, of.map.get("n")) + over(of.typed(of.text).get()) + over(of.typed(new s.Cell()).get())
            + (of.numbers.isEmpty() ? new Left() : new Right()).mark() + (of.numbers.isEmpty() ? new Right() : new Left()).mark()
            + of.bound(of.bounded) + of.bound(of.array) + of.bound(of.order)
            + System.getenv().getOrDefault("no such variable", "none").length()
            + Thread.getAllStackTraces().keySet().iterator().next().getName().isEmpty();
        Object[] values = {"x", 7, new StringBuilder("sb"), null};
        for (int k = 0; ; k++) {
            text += "\n" + k;
            for (int v = 0; v < values.length; v++) {
                String found;
                try { found = use(k, values[v]); if (found == null) return text; }
                catch (ClassCastException e) { found = "CCE"; }
                catch (NullPointerException e) { found = "NPE"; }
                text += " " + found;
            }
        }
    }
}
"#,
    ),
    (
        "Captures.java",
        r#"import s.Open;
class Captures {
    static String over(Object o) { return "object " + o; }
    static String over(Integer o) { return "integer " + o; }
    static String over(String o) { return "text " + o; }
    static String wide(long value) { return "long " + value; }
    static String truth(boolean value) { return "truth " + value; }
    static String whole(Object value) { return "whole " + value; }
    static String use(int kind, Open o) {
        boolean c = kind >= 0;
        Object kept;
        switch (kind) {
            case 0: int i = o.number.get(); return "" + i;
            case 1: long l = o.number.value; return "" + l;
            case 2: boolean b = o.flag.get(); return "" + b;
            case 3: kept = o.number.get(); return "kept " + kept;
            case 4: return over(o.number.get());
            case 5: return over((o.text.value));
            case 6: return over(o.any.get());
            case 7: return wide(o.number.get()) + truth(o.flag.get());
            case 8: return "a" + o.text.get();
            case 9: String s = "s"; s += o.text.get(); return s;
            case 10: kept = c ? o.number.get() : 2.5; return "" + kept;
            case 11: kept = c ? (o.number.get()) : 1; return "" + kept;
            case 12: return whole(c ? o.number.get() : 2.5);
            case 13: int n = c ? o.number.get() : 1; return "" + n;
            case 14: kept = c ? (c ? o.number.get() : 1) : 2.5; return "" + kept;
            case 15: return "" + (o.number.get() + 1) + -o.number.value;
            case 16: return "" + (o.number.get() == 7) + (o.number.get() == null);
            case 17: if (!o.flag.get()) return "no"; return "yes";
            case 18: return "" + new int[9][o.number.get()].length;
            case 19: return "" + (long) o.number.get();
            case 20: return over(c ? o.number.get() : null);
            case 21: return "" + (c ? o.text.get() : "b").length();
            case 22: o.number.get(); return "unused";
            default: return null;
        }
    }
    static String steps(Open o) {
        try { o.failing.run(); return "not thrown"; }
        catch (java.io.IOException e) { return e.getMessage(); }
    }
    static String all() {
        Open open = new Open(7);
        Number sum = open.sum.own();
        Comparable compared = open.sum.own();
        String text = steps(open) + open.person.own().greet() + open.person.get().name()
            + open.plain.own().plain() + open.plain.own().name() + open.named.own().name()
            + sum + compared + open.sum.own().intValue() + over(open.above.get())
            + Open.over(open.number.list()) + Open.over(open.text.list()) + Open.over(open.sum.list())
            + Open.below(open.above.list()) + Open.below(open.number.list()) + Open.below(open.number.above().list())
            + Open.nested(open.number.map()) + Open.nested(open.text.map())
            + open.number.into(open.integers) + open.number.into(open.numbers)
            + open.above.from(open.integers) + open.above.from(open.numbers);
        Object[] values = {7, "x", true, null};
        for (int k = 0; ; k++) {
            text += "\n" + k;
            for (int v = 0; v < values.length; v++) {
                String found;
                try { found = use(k, new Open(values[v])); if (found == null) return text; }
                catch (ClassCastException e) { found = "CCE"; }
                catch (NullPointerException e) { found = "NPE"; }
                text += " " + found;
            }
        }
    }
}
"#,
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
    const REFERENCE: &[&str] = &[
        "-m",
        "jdk.compiler/com.sun.tools.javac.Main",
        "-proc:none",
        "-XDsuppressNotes",
    ];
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
        let options = &["-Xverify:all", "-ea", "-cp", class_path, "Main"];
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
