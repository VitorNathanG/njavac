import capture.Stock;

public class ArgumentOfAnotherCapture {
    public static void main(String[] args) {
        Stock.numbers().containsAll(Stock.numbers());
        Stock.numbers().addAll(Stock.numbers()); // error: NJS0001
    }
}
