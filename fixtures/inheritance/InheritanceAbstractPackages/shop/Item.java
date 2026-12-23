package shop;

public abstract class Item {
    abstract Object text();

    public static String describe(Item item) {
        return "item " + item.text();
    }
}
