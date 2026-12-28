package shops;

public class Shop {
    public String put(Stock.Item item) {
        return item == null ? "nothing" : "item";
    }
}
