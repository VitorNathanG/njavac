import access.deep.Item;
import access.shapes.*;

public class PackageAccess {
    static final int TOTAL = access.deep.Item.SIZE * 2 + access.shapes.Circle.SIDES;
    static final String LABEL = access.deep.Item.NAME + TOTAL;

    static access.other.Item[] others(int count) {
        access.other.Item[] items = new access.other.Item[count];
        for (int i = 0; i < count; i++) {
            items[i] = new access.other.Item(i * 10);
        }
        return items;
    }

    static String name(int size) {
        switch (size) {
            case access.deep.Item.SIZE:
                return "deep";
            case access.other.Item.SIZE:
                return "other";
            default:
                return "none";
        }
    }

    public static void main(String[] args) {
        Item item = new Item();
        item.count += 3;
        access.deep.Item.created++;
        System.out.println(item.describe() + " " + access.deep.Item.created);
        access.other.Item[] others = others(3);
        access.other.Item last = others[others.length - 1];
        System.out.println(last.describe() + " " + last.neighbor().count);
        System.out.println(TOTAL);
        System.out.println(LABEL);
        System.out.println(name(4) + name(9) + name(0));

        Circle circle = Circle.of(2);
        circle.scale(3).scale(2);
        System.out.println(circle.radius);
        Object hidden = circle.center;
        System.out.println("" + circle.center + (hidden == circle.center) + (circle.corners()[1] == hidden));
        circle.center = args.length == 0 ? circle.center : null;
        circle.move(circle.center);
        System.out.println(circle.center);
        System.out.println(access.Root.root.child.child.value);
        access.Root.root.child.value = access.Root.root.value++ + 5;
        System.out.println(access.Root.root.child.value + access.Root.root.value);
    }
}
