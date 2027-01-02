import createdargument.Shelf;

public class ArgumentOfCreatedMember {
    void run() {
        Object book = Shelf.ofTexts().new Book(Shelf.numbers()); // error: NJS0001
    }
}
