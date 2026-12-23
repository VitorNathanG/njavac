package access.deep;

public class Item {
    public static final int SIZE = 4;
    public static final String NAME = "deep item ";
    public static int created;
    public int count = Helper.start();

    public String describe() {
        return Helper.wrap(this);
    }
}

class Helper {
    static int start() {
        Item.created++;
        return Item.created * 100;
    }

    static String wrap(Item item) {
        return "[" + item.count + "]";
    }
}
