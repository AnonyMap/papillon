const component = Appian.Component;
component.onNewValue(({ rating, maximum }) => {
  const stars = document.getElementById('stars');
  stars.replaceChildren();
  for (let i = 1; i <= maximum; i++) {
    const button = document.createElement('button');
    button.textContent = i <= rating ? '★' : '☆';
    button.setAttribute('aria-label', i + ' stars');
    button.onclick = () => component.saveValue('rating', i);
    stars.append(button);
  }
  component.setHeight(54);
  component.setValidations(rating ? [] : ['Choose a rating']);
});
