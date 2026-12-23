package access.shapes;

public class Circle {
    public static final int SIDES = 1;
    public int radius;
    public Point center;

    private Circle(int radius) {
        this.radius = radius;
        center = new Point(radius, -radius);
    }

    public static Circle of(int radius) {
        return new Circle(radius);
    }

    public Circle scale(int factor) {
        radius *= factor;
        return this;
    }

    public Point[] corners() {
        return new Point[] {center, center};
    }

    public void move(Point to) {
        center = new Point(to.x + 1, to.y + 1);
    }
}
