// Methods with a body in interfaces, and `super` with the name of an interface.
public class InterfaceMethods {
    static Object trace(String text) {
        System.out.println("start " + text);
        return text;
    }

    public static void main(String[] args) {
        Countable three = new Tally(3);
        System.out.println(three.sum() + " " + three.describe(true) + " " + three.describe(false));
        System.out.println(Countable.gcd(84, 36) + " " + Countable.widest(2L, 1.5f));

        // The nearest method runs, whatever the type of the receiver.
        Greeting plain = new PlainGreeting();
        Greeting loud = new LoudGreeting();
        System.out.println(plain.greet("a") + " " + loud.greet("b") + " " + ((Shouting) loud).greet("c"));

        // Two inherited methods, of which the class combines both.
        System.out.println(new Bat().move() + ", " + new Bat().both());
        Walker walker = new Bat();
        System.out.println(walker.move());

        // The method of the superclass wins over that of the interface.
        System.out.println(new Penguin().move() + " " + new Penguin().asWalker());

        // The bridge methods of the interface call the most specific method.
        Shaped cube = new Cube();
        Identified named = cube;
        System.out.println(cube.id().length() + " " + named.id() + " " + ((Solid) cube).id());

        // A default method initializes the interface with the class, and a static call only its own.
        new EagerUser();
        System.out.println(Eager.touch());
        System.out.println(Idle.touch());

        System.out.println(new Built(4).total);
        System.out.println(new PlainText("").blank() + " " + new PlainText("ab").blank());
        System.out.println(new PrivateNames().open() + " " + new PrivateNames().secret());
        System.out.println(new LeafPath().path(3));

        // The abstract method of a superclass stands for both default methods.
        FullCrate crate = new FullCrate();
        FirstStock first = crate;
        SecondStock second = crate;
        System.out.println(crate.stock() + " " + first.stock() + " " + second.stock());
    }
}

interface Countable {
    int size();

    default long sum() {
        long total = 0;
        Countable self = null;
        for (int i = 1; i <= size(); i++) {
            if (i % 2 != 0) {
                self = args(i) ? null : this;
            }
            total += self == null ? i : (long) i * self.size();
        }
        return total;
    }

    default String describe(boolean loud) {
        String text;
        if (loud) {
            text = "SIZE " + this.size();
        } else {
            text = "size " + size();
        }
        return text + (args(1) ? "!" : "?");
    }

    private boolean args(int value) {
        return value > size() || twice(value) == 2;
    }

    private static int twice(int value) {
        return value * 2;
    }

    static int gcd(int a, int b) {
        while (b != 0) {
            int rest = a % b;
            a = b;
            b = rest;
        }
        return a;
    }

    static double widest(long a, float b) {
        return a > b ? a : b;
    }
}

class Tally implements Countable {
    private final int size;

    Tally(int size) {
        this.size = size;
    }

    public int size() {
        return size;
    }
}

interface Greeting {
    default String greet(String name) {
        return "hello " + name;
    }
}

interface Shouting extends Greeting {
    default String greet(String name) {
        return Greeting.super.greet(name) + "!";
    }
}

class PlainGreeting implements Greeting {}

class LoudGreeting extends PlainGreeting implements Shouting {}

interface Walker {
    default String move() {
        return "walk";
    }
}

interface Flyer {
    default String move() {
        return "fly";
    }
}

class Bat implements Walker, Flyer {
    // A variable does not hide the interface before `super`.
    private final int Flyer = 2;

    public String move() {
        return Flyer.super.move() + Flyer;
    }

    String both() {
        return Walker.super.move() + "+" + Flyer.super.move();
    }
}

class Bird {
    public String move() {
        return "waddle";
    }
}

class Penguin extends Bird implements Walker {
    String asWalker() {
        return Walker.super.move();
    }
}

interface Identified {
    Object id();
}

interface Shaped extends Identified {
    default CharSequence id() {
        return "shape";
    }
}

interface Solid extends Shaped {
    default String id() {
        return "solid " + Shaped.super.id();
    }
}

class Cube implements Solid {}

interface Eager {
    Object START = InterfaceMethods.trace("Eager");

    default void use() {}

    static String touch() {
        return "touched Eager";
    }
}

class EagerUser implements Eager, Idle {
    static {
        InterfaceMethods.trace("EagerUser");
    }
}

interface Idle {
    Object START = InterfaceMethods.trace("Idle");

    static String touch() {
        return "touched Idle";
    }
}

interface Doubling {
    default int grow(int value) {
        return value * 2;
    }
}

class Built implements Doubling {
    int first = Doubling.super.grow(1);
    int total;

    {
        first += Doubling.super.grow(first);
    }

    Built(int value) {
        total = Doubling.super.grow(value) + first;
    }

    public int grow(int value) {
        return -1;
    }
}

class PlainText implements CharSequence {
    private final String text;

    PlainText(String text) {
        this.text = text;
    }

    public int length() {
        return text.length();
    }

    public char charAt(int index) {
        return text.charAt(index);
    }

    public CharSequence subSequence(int start, int end) {
        return text.subSequence(start, end);
    }

    public boolean isEmpty() {
        return false;
    }

    boolean blank() {
        return CharSequence.super.isEmpty();
    }
}

interface Secretive {
    private String secret() {
        return "interface";
    }

    default String open() {
        return secret();
    }
}

class PrivateNames implements Secretive {
    String secret() {
        return "class";
    }
}

interface RootPath {
    default String path(int depth) {
        return depth == 0 ? "" : "r" + path(depth - 1);
    }
}

interface LeftPath extends RootPath {}

interface RightPath extends RootPath {
    default String path(int depth) {
        return "R" + RootPath.super.path(depth);
    }
}

class LeafPath implements LeftPath, RightPath {}

interface FirstStock {
    default Object stock() {
        return "first";
    }
}

interface SecondStock {
    default Object stock() {
        return "second";
    }
}

abstract class CountedStock {
    public abstract Integer stock();
}

abstract class StockedCrate extends CountedStock implements FirstStock, SecondStock {}

class FullCrate extends StockedCrate {
    public Integer stock() {
        return 7;
    }
}
