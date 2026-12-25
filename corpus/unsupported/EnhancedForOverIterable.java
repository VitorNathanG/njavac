public class EnhancedForOverIterable {
    static void print(java.util.List elements) {
        for (Object element :
                elements) { // error: NJS1001
            System.out.println(element);
        }
    }

    public static void main(String[] args) {
        print(null);
    }
}
