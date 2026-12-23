public class InheritanceAbstract {
    static double total(Figure[] shapes) {
        double total = 0;
        for (int i = 0; i < shapes.length; i++) {
            total += shapes[i].area();
        }
        return total;
    }

    public static void main(String[] args) {
        Figure[] shapes = {new Trapezoid(3), new Circle(2), new Unit()};
        System.out.println(total(shapes));
        for (int i = 0; i < shapes.length; i++) {
            System.out.println(shapes[i].describe() + " " + shapes[i].copy().area());
        }
        Round round = new Circle(5);
        System.out.println(round.copy().radius() + " " + ((Figure) round).copy().describe());
        System.out.println(shapes[0] instanceof Round);
        System.out.println(shapes[1] instanceof Round);
        Reset reset = new Reset();
        System.out.println(reset + " " + ((Base) reset).toString() + " " + reset.hashCode());
    }
}

abstract class Figure {
    final String name;

    Figure(String name) {
        this.name = name;
        System.out.println("new " + name + " " + area());
    }

    abstract double area();

    abstract Figure copy();

    String describe() {
        return name + " of " + area();
    }
}

abstract class Round extends Figure {
    Round(String name) {
        super(name);
    }

    abstract int radius();

    abstract Round copy();

    double area() {
        return 3 * radius() * radius();
    }
}

class Circle extends Round {
    private final int radius;

    Circle(int radius) {
        super("circle");
        this.radius = radius;
    }

    int radius() {
        return radius;
    }

    Circle copy() {
        return new Circle(radius + 1);
    }
}

class Trapezoid extends Figure {
    int side = 1;

    Trapezoid(int side) {
        super("tile");
        this.side = side;
    }

    double area() {
        return side * side;
    }

    Trapezoid copy() {
        return new Trapezoid(side * 2);
    }
}

final class Unit extends Trapezoid {
    Unit() {
        super(1);
    }

    String describe() {
        return "unit " + super.describe();
    }
}

abstract class Base {
    public abstract String toString();

    public abstract int hashCode();
}

class Reset extends Base {
    public String toString() {
        return "reset";
    }

    public int hashCode() {
        return 7;
    }
}
