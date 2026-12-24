public class InheritanceMembers {
    public static void main(String[] args) {
        InheritedSquare square = new InheritedSquare(3);
        Shape shape = square;
        System.out.println(square.name.length + " " + shape.name + " " + ((Shape) square).name);
        System.out.println(square.describe() + " " + shape.describe());
        System.out.println(shape.area() + " " + square.sides() + " " + InheritedSquare.sides());
        System.out.println(Shape.sides() + " " + square.made + " " + Shape.made + " " + InheritedSquare.made);
        InheritedSquare.made = 40;
        shape.made++;
        System.out.println(Shape.made);
        System.out.println(square.change());
        System.out.println(shape.scale + " " + square.scale);
        System.out.println(square.kind(5) + square.kind(7) + square.kind(8) + square.kind(9));
        System.out.println(shape.secret() + " " + square.secret() + " " + square.both(square));
        System.out.println(new Tile().describe() + " " + new Tile().toString());
        System.out.println(square.equals(shape) + " " + (square.hashCode() == shape.hashCode()));
        InheritedSquare none = null;
        System.out.println(none.sides() + none.made + InheritedSquare.CODE);
        System.out.println(none.area());
    }
}

class Shape {
    static final int CODE = 7;
    static int made;
    String name = "shape";
    int scale = 2;
    final int fixed = 5;

    Shape() {
        made++;
    }

    int area() {
        return 0;
    }

    static int sides() {
        return 0;
    }

    String describe() {
        return "a " + name + " of " + area();
    }

    private String hidden() {
        return "hidden in shape";
    }

    String secret() {
        return hidden();
    }

    String both(InheritedSquare square) {
        return ((Shape) square).hidden() + ", " + square.hidden();
    }
}

class InheritedSquare extends Shape {
    static final int NEXT = CODE + 1;
    char[] name = {'s', 'q'};
    int side;

    InheritedSquare(int side) {
        this.side = side;
    }

    int area() {
        return side * side * scale + super.area();
    }

    static int sides() {
        return 4 + Shape.sides();
    }

    String describe() {
        return "square, " + super.describe() + " " + super.name + super.sides() + name.length;
    }

    String hidden() {
        return "seen in square";
    }

    int change() {
        super.scale = 3;
        super.scale += side;
        int before = super.scale++;
        long total = before + (super.scale = super.scale * 2) + scale--;
        super.name += 1;
        super.made -= 1;
        this.scale <<= 1;
        return (int) total + super.scale + super.name.length() + made;
    }

    int kind(int value) {
        switch (value) {
            case CODE:
                return 1;
            case NEXT:
                return 2;
            case InheritedSquare.CODE + 2:
                return 3;
            default:
                byte small = CODE;
                small = fixed;
                return super.CODE * 10 + small;
        }
    }
}

class Tile extends InheritedSquare {
    Tile() {
        super(1);
        scale = 9;
    }

    int area() {
        return -super.area();
    }

    public String toString() {
        return "tile " + (super.toString().length() > 0) + (super.hashCode() == hashCode());
    }
}
