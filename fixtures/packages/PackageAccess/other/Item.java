package access.other;

public class Item {
    public static final int SIZE = access.deep.Item.SIZE + 5;
    public int count;

    public Item(int count) {
        this.count = count;
    }

    protected Item(access.deep.Item item) {
        this(item.count);
    }

    public String describe() {
        return "other" + count;
    }

    public access.deep.Item neighbor() {
        access.deep.Item item = new access.deep.Item();
        item.count = new Item(item).count + count;
        return item;
    }
}
