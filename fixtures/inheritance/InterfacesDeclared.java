// Interfaces of the source: constants, methods with other results, and implementations.
public class InterfacesDeclared {
    static Object log(String text) {
        System.out.println("init " + text);
        return text;
    }

    static int area(Outline[] figures) {
        int sum = 0;
        for (int i = 0; i < figures.length; i++) {
            sum += figures[i].area();
        }
        return sum;
    }

    static String kind(Object value) {
        return "object";
    }

    static String kind(Outline value) {
        return "figure";
    }

    static String kind(Polygon value) {
        return "polygon " + value.sides();
    }

    public static void main(String[] args) {
        Outline[] figures = {new Plate(3), new Coin(), new Plate(1)};
        System.out.println(area(figures));
        System.out.println(kind(figures[0]) + ", " + kind((Polygon) figures[0]) + ", " + kind((Object) "a"));
        System.out.println((figures[1] instanceof Polygon) + " " + (figures[0] == figures[2]) + " " + figures[2]);
        System.out.println(figures[0].equals(figures[0]) + " " + (figures[0].hashCode() == figures[0].hashCode()));

        // A constant initializes no interface, and `new` none without a method with a body.
        System.out.println(Levels.LEVEL + Leveled.NAME + new Leveled().LEVEL);
        System.out.println(Leveled.TOP);
        System.out.println(Levels.MIDDLE);
        // The bridge methods of the interface initialize it with the class.
        Maker maker = new TextMaker();
        System.out.println(maker.make());

        // Each interface sees the same method.
        TextMaker text = new TextMaker();
        PreciseMaker precise = text;
        CharMaker chars = precise;
        System.out.println(text.make().length() + precise.make().length() + chars.make().length());

        // The implementation is inherited, with and without a bridge in the superclass.
        Maker inherited = new Adopted();
        System.out.println(inherited.make());
        inherited = new Again();
        System.out.println(inherited.make() + " " + new Again().make());

        switch (args.length + 7) {
            case Levels.LEVEL:
                System.out.println("seven");
        }
        Expression sum = new Sum(new Literal(2), new Sum(new Literal(3), Expression.ONE));
        System.out.println(sum.value());
        long[][] table = new Tables().rows(2, 5L, 1.5, null);
        System.out.println(table.length + " " + ((Rows) new Tables()).rows(3, 0L, 0, "").length);
        Object many = new Outline[] {new Coin()};
        System.out.println(((Outline[]) many)[0].area() + " " + (many instanceof Polygon[]));
        Outline chosen = args.length == 0 ? (Outline) new Coin() : figures[0];
        System.out.println(chosen.area());
        Copyable copy = new Copied();
        System.out.println(copy.clone());
    }
}

interface Outline {
    int area();

    String toString();
}

interface Polygon extends Outline {
    int sides();
}

class Plate implements Polygon {
    private final int side;

    Plate(int side) {
        this.side = side;
    }

    public int area() {
        return side * side;
    }

    public int sides() {
        return 4;
    }

    public String toString() {
        return "square " + side;
    }
}

class Coin implements Outline {
    public int area() {
        return 100;
    }
}

interface Origins {
    Object TOP = InterfacesDeclared.log("Origins");
    public static final int LEVEL = 7;
}

abstract interface Levels extends Origins {
    Object MIDDLE = InterfacesDeclared.log("Levels"), OTHER = InterfacesDeclared.log("Other");
    String NAME = "level " + LEVEL;
}

class Leveled implements Levels, Origins {
    static {
        InterfacesDeclared.log("Leveled");
    }
}

interface Maker {
    Object make();
}

interface CharMaker extends Maker {
    Object CHARS = InterfacesDeclared.log("CharMaker");

    CharSequence make();
}

interface PreciseMaker extends CharMaker, Maker {
    public abstract String make();
}

class TextMaker implements PreciseMaker {
    public String make() {
        return "text";
    }
}

class Producer {
    public String make() {
        return "produced";
    }
}

class Adopted extends Producer implements Maker {}

class Again extends Adopted implements CharMaker {
    public String make() {
        return "again " + super.make();
    }
}

interface Expression {
    Expression ONE = new Literal(1);

    int value();
}

class Literal implements Expression {
    private final int value;

    Literal(int value) {
        this.value = value;
    }

    public int value() {
        return value;
    }
}

abstract class Binary implements Expression {
    final Expression left;
    final Expression right;

    Binary(Expression left, Expression right) {
        this.left = left;
        this.right = right;
    }

    int both() {
        return left.value() + right.value();
    }
}

class Sum extends Binary {
    Sum(Expression left, Expression right) {
        super(left, right);
    }

    public int value() {
        return both();
    }
}

interface Rows {
    long[][] rows(int count, long value, double other, Object last);
}

class Tables implements Rows {
    public long[][] rows(int count, long value, double other, Object last) {
        return new long[count + (int) other][(int) value];
    }
}

interface Copyable {
    Object clone();
}

class Copied implements Copyable {
    public Object clone() {
        return "copy";
    }
}
